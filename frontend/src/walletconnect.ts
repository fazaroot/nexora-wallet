// Manager WalletConnect v2 (Web3Wallet resmi). Diimpor dinamis dari UI
// supaya bundle awal tidak terbebani. TIDAK PERNAH auto-sign: proposal dan
// request diteruskan ke UI, keputusan manual + kata sandi di sana, hasil
// tanda tangan dari command Rust wc_* dikembalikan lewat respondRequest.
import {
  WC_SUPPORTED_CHAINS,
  WC_SUPPORTED_EVENTS,
  WC_SUPPORTED_METHODS,
  chainLabel,
} from './wc';

export interface WcSessionInfo {
  topic: string;
  peerName: string;
  peerUrl: string;
  chains: string[];
  accounts: string[];
  expiry: number;
}

export interface WcProposal {
  id: number;
  peerName: string;
  peerUrl: string;
  peerIcon: string;
  requiredChains: string[];
  optionalChains: string[];
  methods: string[];
  unsupportedRequiredChains: string[];
}

export interface WcRequest {
  id: number;
  topic: string;
  chainId: string;
  method: string;
  params: unknown;
  peerName: string;
}

export interface WcHandlers {
  onProposal: (proposal: WcProposal) => void;
  onRequest: (request: WcRequest) => void;
  onSessionsChanged: (sessions: WcSessionInfo[]) => void;
  onError: (message: string) => void;
}

export interface WcManager {
  pair: (uri: string) => Promise<void>;
  approveProposal: (id: number) => Promise<void>;
  rejectProposal: (id: number) => Promise<void>;
  respondRequest: (topic: string, id: number, result: unknown) => Promise<void>;
  rejectRequest: (topic: string, id: number, message: string) => Promise<void>;
  disconnect: (topic: string) => Promise<void>;
  listSessions: () => WcSessionInfo[];
}

// Tipe library WalletConnect sangat dalam; di batas ini dipakai any secara
// sadar, semua data yang keluar ke UI sudah dipetakan ke interface di atas.
/* eslint-disable @typescript-eslint/no-explicit-any */
type AnyWallet = any;

function sessionInfo(session: any): WcSessionInfo {
  const namespaces = session?.namespaces ?? {};
  const chains: string[] = [];
  const accounts: string[] = [];
  for (const ns of Object.values<any>(namespaces)) {
    if (Array.isArray(ns?.chains)) chains.push(...ns.chains);
    if (Array.isArray(ns?.accounts)) accounts.push(...ns.accounts);
  }
  return {
    topic: session?.topic ?? '',
    peerName: session?.peer?.metadata?.name ?? 'dApp tanpa nama',
    peerUrl: session?.peer?.metadata?.url ?? '',
    chains,
    accounts,
    expiry: session?.expiry ?? 0,
  };
}

function proposalInfo(id: number, params: any): WcProposal {
  const required = params?.requiredNamespaces ?? {};
  const optional = params?.optionalNamespaces ?? {};
  const chainsOf = (ns: any): string[] =>
    Object.values<any>(ns).flatMap((v) => (Array.isArray(v?.chains) ? v.chains : []));
  const methodsOf = (ns: any): string[] =>
    Object.values<any>(ns).flatMap((v) => (Array.isArray(v?.methods) ? v.methods : []));
  const requiredChains = chainsOf(required);
  return {
    id,
    peerName: params?.proposer?.metadata?.name ?? 'dApp tanpa nama',
    peerUrl: params?.proposer?.metadata?.url ?? '',
    peerIcon: params?.proposer?.metadata?.icons?.[0] ?? '',
    requiredChains,
    optionalChains: chainsOf(optional),
    methods: [...new Set([...methodsOf(required), ...methodsOf(optional)])],
    unsupportedRequiredChains: requiredChains.filter((c) => !(c in WC_SUPPORTED_CHAINS)),
  };
}

export async function createWcManager(
  projectId: string,
  getEvmAddress: () => string,
  handlers: WcHandlers,
): Promise<WcManager> {
  const [{ Web3Wallet }, { Core }, { buildApprovedNamespaces, getSdkError }] =
    await Promise.all([
      import('@walletconnect/web3wallet'),
      import('@walletconnect/core'),
      import('@walletconnect/utils'),
    ]);

  const core = new Core({ projectId });
  const wallet: AnyWallet = await Web3Wallet.init({
    core,
    metadata: {
      name: 'NEXORA Wallet',
      description: 'Dompet non-custodial multi-chain NEXORA',
      url: 'nexora-wallet://app',
      icons: [],
    },
  });

  // Buka koneksi relay eksplisit supaya proposal/request langsung diterima
  // (init saja bersifat lazy sampai ada subscription). Gagal di sini tidak
  // fatal: pairing akan mencoba menghubungkan lagi.
  try {
    await Promise.race([
      (core as AnyWallet).relayer.transportOpen(),
      new Promise((resolve) => setTimeout(resolve, 10_000)),
    ]);
  } catch {
    // abaikan, pairing/request berikutnya yang memicu koneksi ulang
  }

  const pendingProposals = new Map<number, any>();
  const emitSessions = () => {
    try {
      handlers.onSessionsChanged(
        Object.values<any>(wallet.getActiveSessions() ?? {}).map(sessionInfo),
      );
    } catch {
      handlers.onSessionsChanged([]);
    }
  };

  wallet.on('session_proposal', (event: any) => {
    pendingProposals.set(event.id, event.params);
    handlers.onProposal(proposalInfo(event.id, event.params));
  });
  wallet.on('session_request', (event: any) => {
    const sessions = wallet.getActiveSessions() ?? {};
    const peerName =
      sessions[event.topic]?.peer?.metadata?.name ?? 'dApp terhubung';
    handlers.onRequest({
      id: event.id,
      topic: event.topic,
      chainId: event.params?.chainId ?? '',
      method: event.params?.request?.method ?? '',
      params: event.params?.request?.params,
      peerName,
    });
  });
  wallet.on('session_delete', emitSessions);
  wallet.on('session_expire', emitSessions);
  wallet.on('session_update', emitSessions);
  wallet.on('proposal_expire', (event: any) => {
    pendingProposals.delete(event.id);
    handlers.onError('Proposal sesi WalletConnect kedaluwarsa sebelum disetujui.');
  });

  // Proposal/request yang sudah menunggu dari sesi sebelumnya.
  try {
    for (const p of Object.values<any>(wallet.getPendingSessionProposals() ?? {})) {
      if (p?.id && p?.params) {
        pendingProposals.set(p.id, p.params);
        handlers.onProposal(proposalInfo(p.id, p.params));
      }
    }
  } catch {
    // abaikan: daftar pending bersifat opsional
  }
  emitSessions();

  return {
    pair: async (uri: string) => {
      await wallet.pair({ uri });
    },

    approveProposal: async (id: number) => {
      const params = pendingProposals.get(id);
      if (!params) throw new Error('Proposal sudah tidak tersedia (mungkin kedaluwarsa).');
      const info = proposalInfo(id, params);
      if (info.unsupportedRequiredChains.length > 0) {
        throw new Error(
          `dApp meminta jaringan yang tidak didukung: ${info.unsupportedRequiredChains.map(chainLabel).join(', ')}. Tolak proposal ini.`,
        );
      }
      const address = getEvmAddress();
      if (!/^0x[0-9a-fA-F]{40}$/.test(address)) {
        throw new Error('Alamat EVM wallet aktif tidak tersedia. Buka kunci wallet dulu.');
      }
      const requested = [...info.requiredChains, ...info.optionalChains];
      const chains = [...new Set(requested)].filter((c) => c in WC_SUPPORTED_CHAINS);
      if (chains.length === 0) {
        throw new Error('dApp tidak meminta jaringan EVM yang didukung NEXORA Wallet.');
      }
      const approvedNamespaces = buildApprovedNamespaces({
        proposal: params,
        supportedNamespaces: {
          eip155: {
            chains,
            methods: [...WC_SUPPORTED_METHODS],
            events: [...WC_SUPPORTED_EVENTS],
            accounts: chains.map((c) => `${c}:${address}`),
          },
        },
      });
      await wallet.approveSession({ id, namespaces: approvedNamespaces });
      pendingProposals.delete(id);
      emitSessions();
    },

    rejectProposal: async (id: number) => {
      await wallet.rejectSession({ id, reason: getSdkError('USER_REJECTED') });
      pendingProposals.delete(id);
    },

    respondRequest: async (topic: string, id: number, result: unknown) => {
      await wallet.respondSessionRequest({
        topic,
        response: { id, jsonrpc: '2.0', result },
      });
    },

    rejectRequest: async (topic: string, id: number, message: string) => {
      await wallet.respondSessionRequest({
        topic,
        response: {
          id,
          jsonrpc: '2.0',
          error: { code: 5000, message: message || 'Ditolak pengguna di NEXORA Wallet.' },
        },
      });
    },

    disconnect: async (topic: string) => {
      await wallet.disconnectSession({
        topic,
        reason: getSdkError('USER_DISCONNECTED'),
      });
      emitSessions();
    },

    listSessions: () =>
      Object.values<any>(wallet.getActiveSessions() ?? {}).map(sessionInfo),
  };
}
