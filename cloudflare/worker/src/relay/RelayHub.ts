// Durable Object RelayHub: satu instance bernama "global" menampung semua
// koneksi WebSocket HP dan semua request POST /mcp, supaya state konsisten.
//
// Pilihan hibernation: memakai WebSocket Hibernation API
// (ctx.acceptWebSocket + serializeAttachment). Koneksi HP yang idle tidak
// menahan Durable Object tetap hidup; state per koneksi (daftar hash)
// selamat di attachment, dan set hash yang pernah terdaftar selamat di
// DO storage. Pending request dan rate limit memang in-memory: pending
// hanya hidup selama fetch /mcp menunggu (maks 30 detik, selama itu DO
// tidak hibernasi), dan jendela rate limit yang reset saat evict dapat
// diterima untuk batas anti-abuse kasar ini.
//
// Yang disimpan: hanya hash SHA-256 token. Token plaintext, private key,
// dan mnemonic tidak pernah disimpan, dicatat, atau diteruskan ke mana pun
// selain hash token yang dicocokkan di sini.

import { DurableObject } from "cloudflare:workers";
import { isTokenHash, parseBearerToken, sha256Hex } from "../auth/index";
import {
  extractRpcId,
  extractRpcMethod,
  makeJsonRpcError,
  parseJsonRpcPayload,
  RPC_ERROR_CODES,
  type JsonRpcId,
  type JsonRpcObject,
} from "../mcp/index";
import { logEvent } from "../security/audit";
import { jsonResponse } from "../security/headers";
import { SlidingWindowRateLimiter } from "../security/rate-limit";
import {
  INTERNAL_CLIENT_IP_HEADER,
  MAX_MCP_BODY_BYTES,
  MCP_TIMEOUT_MS,
  RATE_LIMIT_CONTROL_PER_MINUTE,
  RATE_LIMIT_HASH_PER_MINUTE,
  RATE_LIMIT_IP_PER_MINUTE,
  RATE_WINDOW_MS,
  type ConnectionAttachment,
  type Env,
} from "../types/index";
import { parseDeviceMessage } from "./messages";

const KNOWN_HASHES_KEY = "known_hashes:v1";

class RelayFailure extends Error {
  constructor(readonly kind: "timeout" | "offline") {
    super(kind);
  }
}

interface PendingRequest {
  hash: string;
  payload: JsonRpcObject;
  resolve: (payload: JsonRpcObject) => void;
  reject: (error: RelayFailure) => void;
  timer: ReturnType<typeof setTimeout>;
}

function readAttachment(ws: WebSocket): ConnectionAttachment {
  const raw: unknown = ws.deserializeAttachment();
  if (
    typeof raw === "object" &&
    raw !== null &&
    "hashes" in raw &&
    Array.isArray(raw.hashes)
  ) {
    const candidate = raw as Partial<ConnectionAttachment>;
    return {
      connectionId:
        typeof candidate.connectionId === "string"
          ? candidate.connectionId
          : "unknown",
      hashes: (candidate.hashes ?? []).filter(isTokenHash),
      ...(typeof candidate.deviceLabel === "string"
        ? { deviceLabel: candidate.deviceLabel }
        : {}),
      connectedAt:
        typeof candidate.connectedAt === "number"
          ? candidate.connectedAt
          : Date.now(),
    };
  }
  return { connectionId: "unknown", hashes: [], connectedAt: Date.now() };
}

function safeSend(ws: WebSocket, message: unknown): boolean {
  try {
    ws.send(JSON.stringify(message));
    return true;
  } catch {
    return false;
  }
}

export class RelayHub extends DurableObject<Env> {
  private readonly pending = new Map<string, PendingRequest>();
  private readonly ipLimiter = new SlidingWindowRateLimiter(
    RATE_LIMIT_IP_PER_MINUTE,
    RATE_WINDOW_MS,
  );
  private readonly hashLimiter = new SlidingWindowRateLimiter(
    RATE_LIMIT_HASH_PER_MINUTE,
    RATE_WINDOW_MS,
  );
  private readonly controlLimiter = new SlidingWindowRateLimiter(
    RATE_LIMIT_CONTROL_PER_MINUTE,
    RATE_WINDOW_MS,
  );

  /** Set hash yang pernah terdaftar; null berarti belum dimuat dari storage. */
  private knownHashes: Set<string> | null = null;
  private knownLoad: Promise<Set<string>> | null = null;
  /** Antrean serialisasi mutasi known set agar register/revoke tidak balapan. */
  private mutationQueue: Promise<void> = Promise.resolve();

  // ---------------------------------------------------------------- fetch

  override async fetch(request: Request): Promise<Response> {
    const { pathname } = new URL(request.url);
    if (pathname === "/relay/connect") return this.handleConnect(request);
    if (pathname === "/mcp") return this.handleMcp(request);
    // Entry point Worker sudah menolak path lain; ini jaring pengaman.
    return jsonResponse({ error: "not_found" }, 404);
  }

  private handleConnect(request: Request): Response {
    const upgrade = request.headers.get("Upgrade")?.toLowerCase() ?? "";
    if (!upgrade.includes("websocket")) {
      return jsonResponse(
        {
          error: "upgrade_required",
          message: "Endpoint ini wajib WebSocket.",
        },
        426,
        { Upgrade: "websocket" },
      );
    }
    const pair = new WebSocketPair();
    const client = pair[0];
    const server = pair[1];
    this.ctx.acceptWebSocket(server);
    const attachment: ConnectionAttachment = {
      connectionId: crypto.randomUUID(),
      hashes: [],
      connectedAt: Date.now(),
    };
    server.serializeAttachment(attachment);
    logEvent("ws_connect", { connections: this.ctx.getWebSockets().length });
    return new Response(null, { status: 101, webSocket: client });
  }

  private async handleMcp(request: Request): Promise<Response> {
    const startedAt = Date.now();
    let rpcMethod: string | null = null;
    const finish = (response: Response): Response => {
      logEvent("mcp_request", {
        status: response.status,
        method: rpcMethod,
        duration_ms: Date.now() - startedAt,
      });
      return response;
    };
    const rpcError = (
      status: number,
      id: JsonRpcId,
      code: number,
      message: string,
      extraHeaders?: Record<string, string>,
    ): Response =>
      finish(
        jsonResponse(makeJsonRpcError(id, code, message), status, extraHeaders),
      );

    // 1) Rate limit per IP, sebelum autentikasi, agar flood tanpa token
    //    pun terbatas. IP diteruskan entry point lewat header internal.
    const clientIp =
      request.headers.get(INTERNAL_CLIENT_IP_HEADER) ?? "unknown";
    const ipLimit = this.ipLimiter.check(clientIp);
    if (!ipLimit.allowed) {
      return rpcError(
        429,
        null,
        RPC_ERROR_CODES.rateLimited,
        "Terlalu banyak request, coba lagi nanti.",
        { "Retry-After": String(ipLimit.retryAfterSeconds) },
      );
    }

    // 2) Bearer token wajib; yang dipakai selanjutnya hanya hash-nya.
    const token = parseBearerToken(request.headers.get("Authorization"));
    if (!token) {
      return rpcError(
        401,
        null,
        RPC_ERROR_CODES.unauthorized,
        "Header Authorization Bearer token wajib dan harus valid.",
      );
    }
    const tokenHash = await sha256Hex(token);

    // 3) Rate limit per hash token.
    const hashLimit = this.hashLimiter.check(tokenHash);
    if (!hashLimit.allowed) {
      return rpcError(
        429,
        null,
        RPC_ERROR_CODES.rateLimited,
        "Terlalu banyak request, coba lagi nanti.",
        { "Retry-After": String(hashLimit.retryAfterSeconds) },
      );
    }

    // 4) Batas ukuran dan validasi JSON-RPC.
    const contentLength = Number(request.headers.get("Content-Length"));
    if (Number.isFinite(contentLength) && contentLength > MAX_MCP_BODY_BYTES) {
      return rpcError(
        413,
        null,
        RPC_ERROR_CODES.payloadTooLarge,
        "Body melebihi batas 256 KB.",
      );
    }
    const bodyText = await request.text();
    if (new TextEncoder().encode(bodyText).byteLength > MAX_MCP_BODY_BYTES) {
      return rpcError(
        413,
        null,
        RPC_ERROR_CODES.payloadTooLarge,
        "Body melebihi batas 256 KB.",
      );
    }
    const parsed = parseJsonRpcPayload(bodyText);
    if (!parsed.ok) {
      return rpcError(
        400,
        null,
        parsed.reason === "invalid_json"
          ? RPC_ERROR_CODES.parseError
          : RPC_ERROR_CODES.invalidRequest,
        parsed.reason === "invalid_json"
          ? "Body bukan JSON valid."
          : "Body wajib satu objek JSON-RPC.",
      );
    }
    const payload = parsed.payload;
    const rpcId = extractRpcId(payload);
    rpcMethod = extractRpcMethod(payload);

    // 5) Bedakan token tidak dikenal (401) vs HP offline (503).
    const known = await this.loadKnownHashes();
    if (!known.has(tokenHash)) {
      return rpcError(
        401,
        rpcId,
        RPC_ERROR_CODES.unauthorized,
        "Token tidak dikenal.",
      );
    }
    const sockets = this.findSocketsForHash(tokenHash);
    if (sockets.length === 0) {
      return rpcError(
        503,
        rpcId,
        RPC_ERROR_CODES.deviceOffline,
        "Perangkat wallet sedang offline. Buka aplikasi NEXORA Wallet di HP lalu coba lagi.",
      );
    }

    // 6) Teruskan payload apa adanya ke HP dan tunggu balasan cocok id.
    const requestId = crypto.randomUUID();
    try {
      const responsePayload = await new Promise<JsonRpcObject>(
        (resolve, reject) => {
          const timer = setTimeout(() => {
            this.pending.delete(requestId);
            reject(new RelayFailure("timeout"));
          }, MCP_TIMEOUT_MS);
          this.pending.set(requestId, {
            hash: tokenHash,
            payload,
            resolve,
            reject,
            timer,
          });
          const sent = sockets.some((ws) =>
            safeSend(ws, {
              type: "mcp_request",
              id: requestId,
              payload,
            }),
          );
          if (!sent) {
            clearTimeout(timer);
            this.pending.delete(requestId);
            reject(new RelayFailure("offline"));
          }
        },
      );
      return finish(jsonResponse(responsePayload, 200));
    } catch (error) {
      if (error instanceof RelayFailure && error.kind === "timeout") {
        return rpcError(
          504,
          rpcId,
          RPC_ERROR_CODES.timeout,
          "Perangkat wallet tidak merespons dalam 30 detik.",
        );
      }
      return rpcError(
        503,
        rpcId,
        RPC_ERROR_CODES.deviceOffline,
        "Perangkat wallet terputus sebelum merespons. Buka aplikasi NEXORA Wallet di HP lalu coba lagi.",
      );
    } finally {
      const pending = this.pending.get(requestId);
      if (pending) {
        clearTimeout(pending.timer);
        this.pending.delete(requestId);
      }
    }
  }

  // ------------------------------------------------------------ WebSocket

  async webSocketMessage(
    ws: WebSocket,
    message: string | ArrayBuffer,
  ): Promise<void> {
    if (typeof message !== "string") {
      safeSend(ws, { type: "error", error: "pesan wajib teks JSON" });
      return;
    }
    const parsed = parseDeviceMessage(message);
    if (!parsed.ok) {
      logEvent("ws_message_invalid", { reason: parsed.error });
      safeSend(ws, { type: "error", error: parsed.error });
      if (parsed.error === "pesan terlalu besar") {
        try {
          ws.close(1009, "Pesan terlalu besar");
        } catch {
          // Socket sudah tertutup; tidak ada yang perlu dilakukan.
        }
      }
      return;
    }

    const deviceMessage = parsed.message;

    // Pesan kontrol dibatasi per koneksi; mcp_response tidak, karena itu
    // balasan yang memang ditunggu request /mcp.
    if (deviceMessage.type !== "mcp_response") {
      const { connectionId } = readAttachment(ws);
      const limit = this.controlLimiter.check(connectionId);
      if (!limit.allowed) {
        logEvent("ws_control_rate_limited", {});
        safeSend(ws, {
          type: "error",
          error: "terlalu banyak pesan kontrol, coba lagi nanti",
        });
        return;
      }
    }

    switch (deviceMessage.type) {
      case "ping":
        safeSend(ws, { type: "pong" });
        return;
      case "register":
        await this.handleRegister(ws, deviceMessage.tokenHashes, deviceMessage.deviceLabel);
        return;
      case "revoke":
        await this.handleRevoke(ws, deviceMessage.tokenHashes);
        return;
      case "mcp_response":
        this.handleMcpResponse(ws, deviceMessage.id, deviceMessage.payload);
        return;
    }
  }

  webSocketClose(
    ws: WebSocket,
    code: number,
    reason: string,
    _wasClean: boolean,
  ): void {
    logEvent("ws_disconnect", {
      code,
      connections: this.ctx.getWebSockets().length,
    });
    this.handleSocketGone(ws);
    if (code !== 1006) {
      try {
        ws.close(code, reason.slice(0, 123));
      } catch {
        // Socket sudah tertutup; abaikan.
      }
    }
  }

  webSocketError(ws: WebSocket, _error: unknown): void {
    logEvent("ws_error", {});
    this.handleSocketGone(ws);
  }

  private async handleRegister(
    ws: WebSocket,
    tokenHashes: string[],
    deviceLabel: string | undefined,
  ): Promise<void> {
    try {
      await this.enqueueMutation(async () => {
        const known = await this.loadKnownHashes();
        let changed = false;
        for (const hash of tokenHashes) {
          if (!known.has(hash)) {
            known.add(hash);
            changed = true;
          }
        }
        if (changed) await this.persistKnownHashes(known);
        // Register ulang mengganti daftar hash koneksi ini sepenuhnya.
        // Hash lama tetap dikenal (503 saat offline) sampai HP mengirim
        // revoke; itulah kontrak pencabutan token.
        const previous = readAttachment(ws);
        const attachment: ConnectionAttachment = {
          connectionId: previous.connectionId,
          hashes: tokenHashes,
          ...(deviceLabel !== undefined ? { deviceLabel } : {}),
          connectedAt: previous.connectedAt,
        };
        ws.serializeAttachment(attachment);
      });
    } catch {
      logEvent("ws_register_failed", { count: tokenHashes.length });
      safeSend(ws, { type: "error", error: "register gagal, coba lagi" });
      return;
    }
    logEvent("ws_register", { count: tokenHashes.length });
    safeSend(ws, { type: "registered", count: tokenHashes.length });
  }

  private async handleRevoke(
    ws: WebSocket,
    tokenHashes: string[],
  ): Promise<void> {
    let removedFromKnown = 0;
    try {
      await this.enqueueMutation(async () => {
        // Hash hanya dihapus dari known set bila tidak ada koneksi lain
        // yang masih mendaftarkannya.
        const otherHashes = new Set<string>();
        for (const other of this.ctx.getWebSockets()) {
          if (other === ws) continue;
          for (const hash of readAttachment(other).hashes) {
            otherHashes.add(hash);
          }
        }
        const known = await this.loadKnownHashes();
        for (const hash of tokenHashes) {
          if (!otherHashes.has(hash) && known.delete(hash)) {
            removedFromKnown++;
          }
        }
        if (removedFromKnown > 0) await this.persistKnownHashes(known);

        const previous = readAttachment(ws);
        const revoked = new Set(tokenHashes);
        ws.serializeAttachment({
          ...previous,
          hashes: previous.hashes.filter((hash) => !revoked.has(hash)),
        });
      });
    } catch {
      logEvent("ws_revoke_failed", { count: tokenHashes.length });
      safeSend(ws, { type: "error", error: "revoke gagal, coba lagi" });
      return;
    }
    logEvent("ws_revoke", {
      count: tokenHashes.length,
      removed_known: removedFromKnown,
    });
    safeSend(ws, { type: "revoked", count: removedFromKnown });
  }

  private handleMcpResponse(
    ws: WebSocket,
    id: string,
    payload: JsonRpcObject,
  ): void {
    const pending = this.pending.get(id);
    if (!pending) {
      // Balasan terlambat (sudah timeout) atau id tidak dikenal: abaikan.
      logEvent("mcp_response_unknown", {});
      return;
    }
    // Hanya koneksi yang mendaftarkan hash token request ini yang boleh
    // menjawabnya, walaupun id-nya UUID yang tidak bisa ditebak.
    if (!readAttachment(ws).hashes.includes(pending.hash)) {
      logEvent("mcp_response_mismatch", {});
      return;
    }
    this.pending.delete(id);
    clearTimeout(pending.timer);
    pending.resolve(payload);
  }

  /**
   * Socket putus/error: request pending untuk hash-nya diteruskan ulang ke
   * koneksi lain yang mendaftarkan hash sama, atau gagal 503 bila tidak ada.
   */
  private handleSocketGone(ws: WebSocket): void {
    const goneHashes = new Set(readAttachment(ws).hashes);
    if (goneHashes.size === 0) return;
    for (const [id, pending] of this.pending) {
      if (!goneHashes.has(pending.hash)) continue;
      const replacement = this.findSocketsForHash(pending.hash, ws)[0];
      const resent =
        replacement !== undefined &&
        safeSend(replacement, {
          type: "mcp_request",
          id,
          payload: pending.payload,
        });
      if (!resent) {
        this.pending.delete(id);
        clearTimeout(pending.timer);
        pending.reject(new RelayFailure("offline"));
      }
    }
  }

  // -------------------------------------------------------------- storage

  private findSocketsForHash(
    hash: string,
    exclude?: WebSocket,
  ): WebSocket[] {
    return this.ctx
      .getWebSockets()
      .filter(
        (ws) =>
          ws !== exclude && readAttachment(ws).hashes.includes(hash),
      );
  }

  private loadKnownHashes(): Promise<Set<string>> {
    if (this.knownHashes) return Promise.resolve(this.knownHashes);
    if (!this.knownLoad) {
      this.knownLoad = this.ctx.storage
        .get<string[]>(KNOWN_HASHES_KEY)
        .then((stored) => {
          const known = new Set((stored ?? []).filter(isTokenHash));
          this.knownHashes = known;
          return known;
        })
        .catch((error: unknown) => {
          this.knownLoad = null;
          throw error;
        });
    }
    return this.knownLoad;
  }

  private async persistKnownHashes(known: Set<string>): Promise<void> {
    await this.ctx.storage.put(KNOWN_HASHES_KEY, [...known]);
  }

  private enqueueMutation<T>(mutation: () => Promise<T>): Promise<T> {
    const run = this.mutationQueue.then(mutation);
    this.mutationQueue = run.then(
      () => undefined,
      () => undefined,
    );
    return run;
  }
}
