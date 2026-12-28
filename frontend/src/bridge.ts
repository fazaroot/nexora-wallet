import { Capacitor, registerPlugin } from '@capacitor/core';

// Kontrak bridge final: plugin 'NexoraWallet', method command({payload})
// payload = JSON string {"cmd": "...", ...args}
// reply   = JSON string {"ok":true,...} | {"ok":false,"error":"..."}
//
// Method plugin tambahan (Kotlin): relayStart/relayStop/relayStatus,
// biometricStatus/biometricEnable/biometricUnlock/biometricDisable.

export interface WalletInfo {
  id: string | number;
  name: string;
  active: boolean;
  created_at: string;
}

export interface WalletStatus {
  vault_exists: boolean;
  locked: boolean;
  relay_url: string;
  auto_lock_minutes: number;
  version: string;
  // v1.1.0 multi-wallet
  wallets?: WalletInfo[];
  active_wallet_id?: string | number | null;
  active_wallet_name?: string | null;
  unusual_activity?: UnusualActivity | null;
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

export interface UnusualActivity {
  wallet_id: number;
  network: string;
  symbol: string;
  /** Delta bertanda, mis. "-90" (tanpa simbol). */
  delta: string;
  delta_display: string;
  delta_raw: string;
  delta_percent: number;
  previous_balance_display: string;
  current_balance_display: string;
  at: string;
}

export interface SecurityChecklist {
  approval_count: number;
  approval_recorded_count: number;
  approval_known_router_count: number;
  auto_lock_minutes: number;
  /** null = belum disinkronkan dari status native biometrik. */
  biometric_enabled: boolean | null;
  notifications_enabled: boolean;
  background_service_enabled: boolean;
  testnets_enabled: boolean;
  trongrid_api_key_configured: boolean;
  pimlico_api_key_configured?: boolean;
  unusual_activity: UnusualActivity | null;
}

export interface WalletSettings {
  relay_url: string;
  auto_lock_minutes: number;
  rpc_urls: Record<string, string>;
  testnets_enabled: boolean;
  // v1.1.0
  notifications_enabled?: boolean;
  background_service_enabled?: boolean;
  wc_project_id?: string;
  // v1.1.1
  /** API key TronGrid lokal; string kosong bila belum diatur. Tidak ikut backup. */
  trongrid_api_key: string;
  /** Status saja; API key Pimlico tidak pernah ditampilkan lagi. */
  pimlico_api_key_configured?: boolean;
  approval_count?: number;
  biometric_enabled?: boolean | null;
  unusual_activity?: UnusualActivity | null;
  security?: SecurityChecklist;
}

export interface Contact {
  id: string | number;
  name: string;
  address: string;
  network: string;
  note: string;
  created_at: string;
}

export interface RecipientCheck {
  valid: boolean;
  // Rust bisa mengirim boolean atau teks peringatan; UI menangani keduanya.
  poisoning_warning: boolean | string | null;
  similar_contact: Contact | string | null;
  known_contact: Contact | string | null;
}

export interface Approval {
  id: string | number;
  network_id: string;
  network_name: string;
  token: string;
  token_symbol: string;
  spender: string;
  spender_label: string;
  allowance_raw: string;
  allowance_display: string;
  unlimited: boolean;
  source: string;
  error: string | null;
}

export interface PricePoint { t: string | number; price: number }
export interface PriceCandle {
  t: string | number;
  open: number;
  high: number;
  low: number;
  close: number;
}
export interface PriceVolume { t: string | number; volume: number }
export interface PriceHistory {
  symbol: string;
  days: number;
  points: PricePoint[];
  candles: PriceCandle[];
  volumes: PriceVolume[];
  source?: string;
}
export interface PortfolioPoint { t: string | number; total_usd: number }

export interface SplToken {
  mint: string;
  symbol: string;
  name: string;
  decimals: number;
  balance_raw: string | null;
  balance_display: string | null;
  token_account: string | null;
  error: string | null;
}

export interface Trc20Token {
  contract: string;
  symbol: string;
  name: string;
  decimals: number;
  balance_raw: string | null;
  balance_display: string | null;
  error: string | null;
  // v1.1.1: saldo cache saat TronGrid 429/gagal jaringan.
  cached_at?: string | null;
  stale?: boolean;
  cache_note?: string | null;
}

/** Pratinjau generik SPL/TRC-20/revoke: field inti sama seperti SendPreview,
 *  field ekstra (rent ATA, energy, dll.) dibaca defensif oleh UI. */
export interface GenericPreview {
  network_id?: string;
  network_name?: string;
  symbol?: string;
  from?: string;
  to?: string;
  amount_display?: string;
  fee_display?: string;
  total_display?: string;
  warnings?: string[];
  [key: string]: unknown;
}

export interface BackupPreview {
  wallets: { name: string; created_at: string }[];
  counts: Record<string, number>;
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
  unusual_activity?: UnusualActivity | null;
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
  gasless?: boolean;
  user_op_hash?: string;
  fee_display?: string;
  fee_raw?: string;
}

export interface GaslessPreview extends SendPreview {
  gasless: true;
  fee_raw: string;
  fee_display_raw: string;
  total_raw: string;
  balance_raw: string;
  balance_display: string;
  remaining_display: string;
  quote_expires_in_seconds: number;
  needs_delegation: boolean;
  delegation_implementation: string;
  paymaster: string;
  entry_point: string;
}

export interface GaslessChainStatus {
  network_id: string;
  network_name: string;
  chain_id: number;
  token: string;
  delegation: 'none' | 'known' | 'unknown' | 'error';
  delegation_detail: string | null;
}

export interface GaslessStatus {
  configured: boolean;
  address: string;
  implementation: string;
  entry_point: string;
  paymaster: string;
  chains: GaslessChainStatus[];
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
  // v1.1.1 filter dust/spam; from_address null bila tidak diketahui.
  from_address?: string | null;
  to_address?: string | null;
  is_dust?: boolean;
  spam_label?: string | null;
}
export type Transaction = HistoryTx;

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

export type SigningGuardRisk = 'low' | 'medium' | 'high' | 'critical';

export interface SigningGuardFinding {
  code: string;
  severity: SigningGuardRisk;
  title: string;
  detail: string;
  /** Teks pengakuan wajib untuk severity high/critical. */
  ack_text?: string;
}

export interface SigningGuardSummary {
  function_name: string;
  token: string | null;
  amount_display: string | null;
  spender: string | null;
  to: string | null;
  native_value_display: string;
}

export interface SigningGuardSimulation {
  /** true sukses, false revert/tidak tersedia, null tidak berlaku. */
  ok: boolean | null;
  status: 'ok' | 'revert' | 'unavailable' | 'not_applicable' | 'not_run';
  revert_reason?: string;
}

export interface SigningGuard {
  risk: SigningGuardRisk;
  findings: SigningGuardFinding[];
  summary: SigningGuardSummary;
  simulation: SigningGuardSimulation;
  blocked: boolean;
  block_reason?: string;
}

export interface AnalyzeSigningArgs {
  kind?: 'transaction' | 'personal_sign' | 'typed_data';
  network_id?: string;
  to?: string;
  value_wei?: string;
  value?: string;
  data?: string;
  data_hex?: string;
  message?: string;
  typed_data_json?: string;
  typed_data?: Record<string, unknown>;
  simulate?: boolean;
  source?: 'internal' | 'walletconnect';
  internal?: boolean;
}

export interface WcGuardOptions {
  /** Wajib true untuk risiko high/critical setelah pengguna membaca finding. */
  guard_acknowledged?: boolean;
  dapp_name?: string;
  dapp_domain?: string;
  network_id?: string;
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
  // v1.1.0 native
  scanQr(): Promise<{ text?: string; cancelled?: boolean; error?: string }>;
  notify(options: { title: string; body: string; id?: number }): Promise<{ ok: boolean }>;
  requestNotificationPermission(): Promise<{ granted: boolean }>;
  setBackgroundService(options: { enabled: boolean; relayUrl: string }): Promise<{ ok: boolean; error?: string }>;
  backgroundStatus(): Promise<{ running: boolean; relayConnected: boolean }>;
  saveBackupFile(options: { filename: string; contentBase64: string }): Promise<{ ok: boolean; error?: string }>;
  pickBackupFile(): Promise<{ filename?: string; contentBase64?: string; cancelled?: boolean; error?: string }>;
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

  /** Akses command Rust generik persis kontrak (cmd + args). */
  command,

  createWallet: (password: string, wordCount: 12 | 24, name?: string) =>
    command<{ mnemonic: string; addresses: Address[]; wallet_id?: string | number; wallets?: WalletInfo[] }>(
      'create_wallet',
      { password, word_count: wordCount, ...(name ? { name } : {}) },
    ),

  importWallet: (mnemonic: string, password: string, name?: string) =>
    command<{ addresses: Address[]; wallet_id?: string | number; wallets?: WalletInfo[] }>(
      'import_wallet',
      { mnemonic, password, ...(name ? { name } : {}) },
    ),

  unlock: (password: string, walletId?: string | number) =>
    command<{ addresses: Address[] }>('unlock', {
      password,
      ...(walletId !== undefined ? { wallet_id: walletId } : {}),
    }),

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

  // --- v1.1.0: multi-wallet ---
  listWallets: () =>
    command<{ wallets: WalletInfo[]; active_wallet_id?: string | number | null }>('list_wallets'),
  switchWallet: (walletId: string | number, password: string) =>
    command<{ addresses: Address[]; wallets?: WalletInfo[] }>('switch_wallet', {
      wallet_id: walletId, password,
    }),
  renameWallet: (id: string | number, name: string) =>
    command<{ wallets?: WalletInfo[] }>('rename_wallet', { id, name }),
  deleteWallet: (id: string | number, password: string) =>
    command<{ wallets?: WalletInfo[]; addresses?: Address[] }>('delete_wallet', { id, password }),

  // --- v1.1.0: buku alamat ---
  listContacts: () => command<{ contacts: Contact[] }>('list_contacts'),
  addContact: (args: { name: string; address: string; network: string; note?: string }) =>
    command<{ contact?: Contact; contacts?: Contact[] }>('add_contact', { ...args }),
  updateContact: (args: { id: string | number; name: string; address: string; network: string; note?: string }) =>
    command<{ contact?: Contact; contacts?: Contact[] }>('update_contact', { ...args }),
  deleteContact: (id: string | number) =>
    command<{ contacts?: Contact[] }>('delete_contact', { id }),
  checkRecipient: (address: string, network: string) =>
    command<RecipientCheck>('check_recipient', { address, network }),

  // --- v1.1.0: approval manager ---
  listApprovals: () => command<{ approvals: Approval[] }>('list_approvals'),
  checkApproval: (networkId: string, token: string, spender: string) =>
    command<{ approval: Approval }>('check_approval', {
      network_id: networkId, token, spender,
    }),
  revokePreview: (networkId: string, token: string, spender: string) =>
    command<GenericPreview>('revoke_preview', { network_id: networkId, token, spender }),
  revokeExecute: (networkId: string, token: string, spender: string, password: string) =>
    command<SendResult>('revoke_execute', {
      network_id: networkId, token, spender, password,
    }),

  // --- v1.1.0: grafik ---
  priceHistory: (symbol: string, days: number) =>
    command<PriceHistory>('price_history', { symbol, days }),
  portfolioHistory: () =>
    command<{ points: PortfolioPoint[] }>('portfolio_history'),

  // --- v1.1.0: SPL & TRC-20 ---
  splTokens: () => command<{ tokens: SplToken[] }>('spl_tokens'),
  splSendPreview: (mint: string, to: string, amount: string) =>
    command<GenericPreview>('spl_send_preview', { mint, to, amount }),
  splSendExecute: (mint: string, to: string, amount: string, password: string) =>
    command<SendResult>('spl_send_execute', { mint, to, amount, password }),
  trc20Tokens: () => command<{ tokens: Trc20Token[] }>('trc20_tokens'),
  trc20SendPreview: (contract: string, to: string, amount: string) =>
    command<GenericPreview>('trc20_send_preview', { contract, to, amount }),
  trc20SendExecute: (contract: string, to: string, amount: string, password: string) =>
    command<SendResult>('trc20_send_execute', { contract, to, amount, password }),

  // --- v1.1.0: backup terenkripsi ---
  backupExport: (password: string) =>
    command<{ filename: string; content_base64: string }>('backup_export', { password }),
  backupPreview: (contentBase64: string, password: string) =>
    command<BackupPreview>('backup_preview', { content_base64: contentBase64, password }),
  backupImport: (contentBase64: string, password: string, mode: 'add' | 'replace') =>
    command<{ wallets?: WalletInfo[]; addresses?: Address[] }>('backup_import', {
      content_base64: contentBase64, password, mode,
    }),

  // --- v1.1.0: WalletConnect signing (selalu konfirmasi password di UI) ---
  wcPersonalSign: (message: string, password: string, options?: WcGuardOptions) =>
    command<{ signature: string; address: string; guard?: SigningGuard }>(
      'wc_personal_sign',
      { message, password, ...(options ?? {}) },
    ),
  wcSignTypedData: (typedDataJson: string, password: string, options?: WcGuardOptions) =>
    command<{ signature: string; address?: string; guard?: SigningGuard }>(
      'wc_sign_typed_data',
      { typed_data_json: typedDataJson, password, ...(options ?? {}) },
    ),
  wcSendTransaction: (args: {
    network_id: string; to: string; value_wei: string; data: string; password: string;
  } & WcGuardOptions) =>
    command<SendResult & { guard?: SigningGuard }>('wc_send_transaction', { ...args }),

  // --- v1.1.0: pengaturan notifikasi/background/WC ---
  setNotifications: (enabled: boolean) =>
    command<Record<string, never>>('set_notifications', { enabled }),
  setBackgroundServiceSetting: (enabled: boolean) =>
    command<Record<string, never>>('set_background_service', { enabled }),
  setWcProjectId: (projectId: string) =>
    command<Record<string, never>>('set_wc_project_id', { project_id: projectId }),

  // --- v1.1.1: API key TronGrid (kosong = hapus), Signing Guard, keamanan ---
  setTrongridApiKey: (apiKey: string) =>
    command<{ trongrid_api_key: string; configured: boolean }>(
      'set_trongrid_api_key',
      { api_key: apiKey },
    ),
  analyzeSigning: (args: AnalyzeSigningArgs) =>
    command<{ guard: SigningGuard }>('analyze_signing', { ...args }),
  recordWcApproval: (args: {
    network_id: string;
    token: string;
    spender: string;
    token_symbol?: string;
    dapp_name?: string;
    dapp_domain?: string;
    spender_label?: string;
  }) =>
    command<{ recorded: boolean; id: number; spender_label: string }>(
      'record_wc_approval',
      { ...args },
    ),
  observeBalance: (args: {
    network_id: string;
    symbol?: string;
    balance_raw: string;
    decimals?: number;
    contract_address?: string;
  }) =>
    command<{ recorded: boolean; unusual_activity: UnusualActivity | null }>(
      'observe_balance',
      { ...args },
    ),
  dismissUnusualActivity: () =>
    command<{ unusual_activity: null }>('dismiss_unusual_activity'),
  setBiometricEnabled: (enabled: boolean) =>
    command<Record<string, never>>('set_biometric_enabled', { enabled }),

  // --- v1.2.0: gasless Pimlico (key tidak pernah dikembalikan) ---
  setPimlicoApiKey: (apiKey: string) =>
    command<{ configured: boolean }>('set_pimlico_api_key', { api_key: apiKey }),
  gaslessStatus: () => command<GaslessStatus>('gasless_status'),
  gaslessPreview: (args: {
    network_id: string;
    contract_address: string | null;
    to: string;
    amount: string;
  }) => command<GaslessPreview>('gasless_preview', { ...args }),
  gaslessExecute: (args: {
    network_id: string;
    contract_address: string | null;
    to: string;
    amount: string;
    password: string;
    approved_max_fee_raw?: string;
    delegation_acknowledged?: boolean;
  }) => command<SendResult>('gasless_execute', { ...args }),
  gaslessRevokeDelegation: (networkId: string, password: string) =>
    command<SendResult & { network_id: string }>('gasless_revoke_delegation', {
      network_id: networkId, password,
    }),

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

  // --- v1.1.0: method native plugin (Kotlin), fallback jujur di browser ---

  scanQr: async (): Promise<{ text?: string; cancelled?: boolean; error?: string }> => {
    if (!isNative) return { error: BROWSER_MSG };
    return Native.scanQr();
  },

  notify: async (title: string, body: string, id?: number): Promise<boolean> => {
    if (!isNative) return false;
    try {
      const res = await Native.notify({ title, body, ...(id !== undefined ? { id } : {}) });
      return !!res.ok;
    } catch {
      return false;
    }
  },

  requestNotificationPermission: async (): Promise<boolean> => {
    if (!isNative) return false;
    try {
      return !!(await Native.requestNotificationPermission()).granted;
    } catch {
      return false;
    }
  },

  setBackgroundService: async (enabled: boolean, relayUrl: string): Promise<void> => {
    requireNative();
    const res = await Native.setBackgroundService({ enabled, relayUrl });
    if (!res.ok) throw new Error(res.error || 'Gagal mengubah layanan latar belakang.');
  },

  backgroundStatus: async (): Promise<{ running: boolean; relayConnected: boolean }> => {
    if (!isNative) return { running: false, relayConnected: false };
    try {
      return await Native.backgroundStatus();
    } catch {
      return { running: false, relayConnected: false };
    }
  },

  saveBackupFile: async (filename: string, contentBase64: string): Promise<void> => {
    requireNative();
    const res = await Native.saveBackupFile({ filename, contentBase64 });
    if (!res.ok) throw new Error(res.error || 'Gagal menyimpan file backup.');
  },

  pickBackupFile: async (): Promise<{
    filename?: string; contentBase64?: string; cancelled?: boolean; error?: string;
  }> => {
    if (!isNative) return { error: BROWSER_MSG };
    return Native.pickBackupFile();
  },
};
