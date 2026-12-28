import { Capacitor, registerPlugin } from '@capacitor/core';

// Kontrak bridge final: plugin 'NexoraWallet', method command({payload})
// payload = JSON string {"cmd": "...", ...args}
// reply   = JSON string {"ok":true,...} | {"ok":false,"error":"..."}
//
// Method plugin tambahan (Kotlin): relayStart/relayStop/relayStatus,
// biometricStatus/biometricEnable/biometricUnlock/biometricDisable.

export interface WalletStatus {
  vault_exists: boolean;
  locked: boolean;
  relay_url: string;
  auto_lock_minutes: number;
  version: string;
}

export interface Address {
  network_id: string;
  network_name: string;
  symbol: string;
  address: string;
  derivation_path: string;
}

export interface McpToken {
  id: number;
  label: string;
  scopes: string[];
  created_at: string;
  revoked: boolean;
}

export interface CustomToken {
  id: number;
  network: string;
  contract_address: string;
  symbol: string | null;
  decimals: number | null;
  favorite: boolean;
  verified: boolean;
  metadata_status: string;
}

export interface TokenMetadata {
  name: string;
  symbol: string;
  decimals: number;
  total_supply_display: string;
}

export interface WalletSettings {
  relay_url: string;
  auto_lock_minutes: number;
  rpc_urls: Record<string, string>;
  testnets_enabled: boolean;
}

export interface PortfolioAsset {
  id: string | number;
  network_id: string;
  network_name: string;
  symbol: string;
  name: string;
  kind: 'native' | 'token';
  contract_address: string | null;
  decimals: number;
  address: string;
  balance_raw: string | null;
  balance_display: string | null;
  usd_value: number | null;
  error: string | null;
}

export interface Portfolio {
  assets: PortfolioAsset[];
  total_usd: number | null;
  updated_at: string;
  prices_updated_at: string | null;
  stale: boolean;
  partial?: boolean;
  failed_count?: number;
}

export interface SendPreview {
  network_id: string;
  network_name: string;
  symbol: string;
  from: string;
  to: string;
  amount_display: string;
  fee_display: string;
  total_display: string;
  warnings: string[];
}

export interface SendResult {
  tx_hash: string;
  explorer_url: string;
  status: string;
}

export interface HistoryTx {
  id: string | number;
  network_id: string;
  tx_hash: string;
  direction: string;
  amount: string;
  fee: string;
  status: string;
  created_at: string;
  explorer_url: string;
}

export interface InspectResult {
  category: string;
  reasons: string[];
  source: string;
  metadata: TokenMetadata;
  indicators: Record<string, unknown>;
}

export interface SwapQuote {
  dex: string;
  router: string;
  symbol_in: string;
  symbol_out: string;
  amount_out_display: string;
  min_received_display: string;
  price_impact_percent: number | null;
  path: string[];
  needs_approval: boolean;
  warnings: string[];
}

export interface SwapResult {
  tx_hash: string;
  approval_tx_hash: string | null;
  explorer_url: string;
  status: string;
}

export interface AiDraft {
  id: string | number;
  network_id: string;
  to: string;
  amount: string;
  symbol: string;
  note: string;
  created_at: string;
}

export interface McpLogEntry {
  ts: string;
  tool: string;
  status: string;
}

export interface RelayStatus {
  connected: boolean;
  lastError: string;
}

export interface BiometricStatus {
  available: boolean;
  enabled: boolean;
}

interface NexoraWalletPlugin {
  command(options: { payload: string }): Promise<{ reply: string }>;
  relayStart(options: { url: string }): Promise<{ ok: boolean; error?: string }>;
  relayStop(): Promise<{ ok: boolean; error?: string }>;
  relayStatus(): Promise<RelayStatus>;
  biometricStatus(): Promise<BiometricStatus>;
  biometricEnable(options: { password: string }): Promise<{ ok: boolean; error?: string }>;
  biometricUnlock(): Promise<{ reply: string }>;
  biometricDisable(): Promise<{ ok: boolean; error?: string }>;
}

const Native = registerPlugin<NexoraWalletPlugin>('NexoraWallet');

export const isNative = Capacitor.isNativePlatform();

const BROWSER_MSG = 'Fitur ini hanya tersedia di aplikasi Android NEXORA Wallet.';

type Reply = { ok: boolean; error?: string; [key: string]: unknown };

function parseReply<T>(reply: string): T {
  let parsed: Reply;
  try {
    parsed = JSON.parse(reply) as Reply;
  } catch {
    throw new Error('Respons native tidak valid.');
  }
  if (!parsed.ok) {
    throw new Error(parsed.error || 'Perintah native gagal.');
  }
  return parsed as T;
}

async function command<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  if (!isNative) {
    throw new Error(BROWSER_MSG);
  }
  const { reply } = await Native.command({ payload: JSON.stringify({ cmd, ...args }) });
  return parseReply<T>(reply);
}

function requireNative(): void {
  if (!isNative) {
    throw new Error(BROWSER_MSG);
  }
}

export const bridge = {
  status: () => command<WalletStatus>('status'),

  createWallet: (password: string, wordCount: 12 | 24) =>
    command<{ mnemonic: string; addresses: Address[] }>('create_wallet', {
      password,
      word_count: wordCount,
    }),

  importWallet: (mnemonic: string, password: string) =>
    command<{ addresses: Address[] }>('import_wallet', { mnemonic, password }),

  unlock: (password: string) =>
    command<{ addresses: Address[] }>('unlock', { password }),

  lock: () => command<Record<string, never>>('lock'),

  getAddresses: () => command<{ addresses: Address[] }>('get_addresses'),

  getSettings: () => command<WalletSettings>('get_settings'),

  setRelayUrl: (url: string) => command<Record<string, never>>('set_relay_url', { url }),

  setAutoLock: (minutes: number) =>
    command<Record<string, never>>('set_auto_lock', { minutes }),

  setRpcUrl: (networkId: string, url: string) =>
    command<Record<string, never>>('set_rpc_url', { network_id: networkId, url }),

  setTestnets: (enabled: boolean) =>
    command<Record<string, never>>('set_testnets', { enabled }),

  generateMcpToken: (label: string) =>
    command<{ token: string; id: number }>('generate_mcp_token', { label }),

  listMcpTokens: () => command<{ tokens: McpToken[] }>('list_mcp_tokens'),

  revokeMcpToken: (id: number) => command<Record<string, never>>('revoke_mcp_token', { id }),

  // Kontrak baru: {network_id, contract_address} dan metadata on-chain nyata
  // ikut dikembalikan. Field `network` lama tetap dikirim untuk kompatibilitas.
  addCustomToken: (networkId: string, contractAddress: string) =>
    command<{ token: CustomToken; metadata: TokenMetadata }>('add_custom_token', {
      network_id: networkId,
      network: networkId,
      contract_address: contractAddress,
    }),

  listCustomTokens: () => command<{ tokens: CustomToken[] }>('list_custom_tokens'),

  removeCustomToken: (id: number) =>
    command<Record<string, never>>('remove_custom_token', { id }),

  toggleFavoriteToken: (id: number) =>
    command<{ token: CustomToken }>('toggle_favorite_token', { id }),

  validateContractAddress: (networkId: string, address: string) =>
    command<{ valid: boolean; checksummed?: string; error?: string }>(
      'validate_contract_address',
      { network_id: networkId, network: networkId, address, contract_address: address },
    ),

  inspectToken: (networkId: string, contractAddress: string) =>
    command<InspectResult>('inspect_token', {
      network_id: networkId,
      contract_address: contractAddress,
    }),

  getPortfolio: () => command<Portfolio>('get_portfolio'),

  sendPreview: (args: {
    network_id: string;
    contract_address: string | null;
    to: string;
    amount: string;
  }) => command<SendPreview>('send_preview', { ...args }),

  sendExecute: (args: {
    network_id: string;
    contract_address: string | null;
    to: string;
    amount: string;
    password: string;
  }) => command<SendResult>('send_execute', { ...args }),

  getHistory: () => command<{ transactions: HistoryTx[] }>('get_history'),

  refreshHistory: () => command<{ transactions: HistoryTx[] }>('refresh_history'),

  swapQuote: (args: {
    network_id: string;
    token_in: string;
    token_out: string;
    amount: string;
    slippage_bps: number;
  }) => command<SwapQuote>('swap_quote', { ...args }),

  swapExecute: (args: {
    network_id: string;
    token_in: string;
    token_out: string;
    amount: string;
    slippage_bps: number;
    password: string;
  }) => command<SwapResult>('swap_execute', { ...args }),

  listDrafts: () => command<{ drafts: AiDraft[] }>('list_drafts'),

  dismissDraft: (id: string | number) =>
    command<Record<string, never>>('dismiss_draft', { id }),

  mcpStatus: () => command<{ request_log: McpLogEntry[] }>('mcp_status'),

  // --- Method plugin tambahan (Kotlin), fallback jujur di browser ---

  relayStart: async (url: string): Promise<void> => {
    requireNative();
    const res = await Native.relayStart({ url });
    if (!res.ok) throw new Error(res.error || 'Gagal menghubungkan relay MCP.');
  },

  relayStop: async (): Promise<void> => {
    requireNative();
    const res = await Native.relayStop();
    if (!res.ok) throw new Error(res.error || 'Gagal memutuskan relay MCP.');
  },

  relayStatus: async (): Promise<RelayStatus> => {
    if (!isNative) {
      return { connected: false, lastError: BROWSER_MSG };
    }
    return Native.relayStatus();
  },

  biometricStatus: async (): Promise<BiometricStatus> => {
    if (!isNative) {
      return { available: false, enabled: false };
    }
    return Native.biometricStatus();
  },

  biometricEnable: async (password: string): Promise<void> => {
    requireNative();
    const res = await Native.biometricEnable({ password });
    if (!res.ok) throw new Error(res.error || 'Gagal mengaktifkan unlock biometrik.');
  },

  biometricUnlock: async (): Promise<{ addresses: Address[] }> => {
    requireNative();
    const { reply } = await Native.biometricUnlock();
    return parseReply<{ addresses: Address[] }>(reply);
  },

  biometricDisable: async (): Promise<void> => {
    requireNative();
    const res = await Native.biometricDisable();
    if (!res.ok) throw new Error(res.error || 'Gagal menonaktifkan unlock biometrik.');
  },
};
