import { useCallback, useEffect, useRef, useState } from 'react';
import QRCode from 'qrcode';
// Logo kripto terbundel lokal (offline), paket cryptocurrency-icons
// lisensi CC0-1.0 — lihat README. Tidak ada fetch logo saat runtime.
import btcLogo from 'cryptocurrency-icons/svg/color/btc.svg';
import ltcLogo from 'cryptocurrency-icons/svg/color/ltc.svg';
import ethLogo from 'cryptocurrency-icons/svg/color/eth.svg';
import bnbLogo from 'cryptocurrency-icons/svg/color/bnb.svg';
import polLogo from 'cryptocurrency-icons/svg/color/matic.svg';
import solLogo from 'cryptocurrency-icons/svg/color/sol.svg';
import trxLogo from 'cryptocurrency-icons/svg/color/trx.svg';
import usdtLogo from 'cryptocurrency-icons/svg/color/usdt.svg';
import {
  bridge,
  isNative,
  type Address,
  type AiDraft,
  type BiometricStatus,
  type CustomToken,
  type HistoryTx,
  type InspectResult,
  type McpLogEntry,
  type McpToken,
  type Portfolio,
  type PortfolioAsset,
  type RelayStatus,
  type SendPreview,
  type SendResult,
  type SwapQuote,
  type SwapResult,
  type TokenMetadata,
  type WalletSettings,
  type WalletStatus,
} from './bridge';
import {
  correctPrefixLength,
  isKnownWord,
  isOrderCorrect,
  shuffledIndices,
  splitPhrase,
  suggestWords,
} from './mnemonic';

type Phase = 'loading' | 'browser' | 'error' | 'onboarding' | 'unlock' | 'main';
type OnboardingStep = 'choose' | 'create' | 'mnemonic' | 'confirm' | 'import';
type Page = 'dashboard' | 'assets' | 'send' | 'swap' | 'ai' | 'settings' | 'history';

const APP_VERSION = '1.0.2';

const NETWORK_LABEL: Record<string, string> = {
  bitcoin: 'Bitcoin',
  litecoin: 'Litecoin',
  ethereum: 'Ethereum',
  bnb: 'BNB Smart Chain',
  polygon: 'Polygon',
  solana: 'Solana',
  tron: 'Tron',
};

function networkLabel(id: string): string {
  return NETWORK_LABEL[id] || id.replace(/_/g, ' ').replace(/\b\w/g, (c) => c.toUpperCase());
}

const EVM_NETWORKS = [
  { id: 'ethereum', label: 'Ethereum', nativeSymbol: 'ETH' },
  { id: 'bnb', label: 'BNB Smart Chain', nativeSymbol: 'BNB' },
  { id: 'polygon', label: 'Polygon', nativeSymbol: 'POL' },
];

const USDT_CONTRACT: Record<string, string> = {
  ethereum: '0xdAC17F958D2ee523a2206206994597C13D831ec7',
  bnb: '0x55d398326f99059fF775485246999027B3197955',
  polygon: '0xc2132D05D31c914a87C6611C10748AEb04B58e8F',
};

const AUTO_LOCK_OPTIONS = [
  { minutes: 1, label: '1 menit' },
  { minutes: 5, label: '5 menit' },
  { minutes: 15, label: '15 menit' },
  { minutes: 30, label: '30 menit' },
  { minutes: 0, label: 'Nonaktif (tidak disarankan)' },
];

const SLIPPAGE_OPTIONS = [
  { bps: 10, label: '0,1%' },
  { bps: 50, label: '0,5%' },
  { bps: 100, label: '1%' },
  { bps: 300, label: '3%' },
];

export interface SendPrefill {
  network_id: string;
  contract_address: string | null;
  symbol?: string;
  to?: string;
  amount?: string;
  note?: string;
  nonce: number;
}

function sanitizeErrorText(raw: string): string {
  // Pertahanan terakhir di UI: body HTML/JSON mentah dari RPC tidak
  // boleh tampil; buang tag, ratakan spasi, potong 160 karakter.
  const noTags = raw.replace(/<[^>]*>/g, ' ');
  const collapsed = noTags.replace(/\s+/g, ' ').trim();
  const relabeled = collapsed.replace(/^Input tidak valid:\s*(POST|GET) gagal:/, 'Koneksi jaringan gagal:');
  return relabeled.length > 160 ? `${relabeled.slice(0, 157).trimEnd()}…` : relabeled;
}

function errText(e: unknown): string {
  return sanitizeErrorText(e instanceof Error ? e.message : String(e));
}

function fmtUsd(v: number | null | undefined): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return '—';
  return `$${v.toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 })}`;
}

function fmtDate(raw: string | null | undefined): string {
  if (!raw) return '—';
  // Data lama v1.0.0 memakai format "epoch:<detik>"; tetap diformat.
  const epochMatch = /^epoch:(\d+)$/.exec(raw.trim());
  const d = epochMatch ? new Date(Number(epochMatch[1]) * 1000) : new Date(raw);
  if (Number.isNaN(d.getTime())) return '—';
  return d.toLocaleString('id-ID', {
    day: 'numeric', month: 'short', year: 'numeric', hour: '2-digit', minute: '2-digit',
  });
}

function txStatusLabel(status: string): string {
  const s = status.toLowerCase();
  if (s.includes('pend')) return 'Pending';
  if (s.includes('confirm') || s.includes('success') || s === 'ok') return 'Terkonfirmasi';
  if (s.includes('fail') || s.includes('error') || s.includes('revert')) return 'Gagal';
  return status;
}

function txStatusClass(status: string): string {
  const s = status.toLowerCase();
  if (s.includes('pend')) return 'chip warn';
  if (s.includes('confirm') || s.includes('success') || s === 'ok') return 'chip ok';
  if (s.includes('fail') || s.includes('error') || s.includes('revert')) return 'chip danger';
  return 'chip';
}

function directionLabel(direction: string): string {
  const d = direction.toLowerCase();
  if (d.includes('in') || d.includes('receive') || d.includes('masuk')) return 'Masuk';
  if (d.includes('out') || d.includes('send') || d.includes('keluar')) return 'Keluar';
  return direction;
}

async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    try {
      const ta = document.createElement('textarea');
      ta.value = text;
      ta.style.position = 'fixed';
      ta.style.opacity = '0';
      document.body.appendChild(ta);
      ta.select();
      const ok = document.execCommand('copy');
      document.body.removeChild(ta);
      return ok;
    } catch {
      return false;
    }
  }
}

function Icon({ d }: { d: string }) {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.9"
      strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d={d} />
    </svg>
  );
}

const ICONS = {
  dashboard: 'M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z',
  assets: 'M12 3l9 5-9 5-9-5 9-5zM3 13l9 5 9-5',
  send: 'M22 2L11 13M22 2l-7 20-4-9-9-4 20-7z',
  swap: 'M7 4L3 8l4 4M3 8h13M17 20l4-4-4-4M21 16H8',
  ai: 'M12 3a4 4 0 014 4v1a4 4 0 01-8 0V7a4 4 0 014-4zM5 21v-1a7 7 0 0114 0v1',
  settings:
    'M12 15a3 3 0 100-6 3 3 0 000 6zM19 12a7 7 0 00-.1-1.2l2-1.6-2-3.4-2.4 1a7 7 0 00-2-1.2L14 3h-4l-.5 2.6a7 7 0 00-2 1.2l-2.4-1-2 3.4 2 1.6A7 7 0 005 12c0 .4 0 .8.1 1.2l-2 1.6 2 3.4 2.4-1a7 7 0 002 1.2L10 21h4l.5-2.6a7 7 0 002-1.2l2.4 1 2-3.4-2-1.6c.1-.4.1-.8.1-1.2z',
  lock: 'M6 11V8a6 6 0 0112 0v3M5 11h14v10H5zM12 15v2',
  copy: 'M9 9h11v11H9zM5 15H4V4h11v1',
  check: 'M4 12.5l5 5L20 6.5',
  star: 'M12 3l2.7 5.6 6.1.8-4.4 4.3 1 6.1-5.4-2.9-5.4 2.9 1-6.1L3.2 9.4l6.1-.8L12 3z',
  trash: 'M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v6M14 11v6',
  alert: 'M12 3L2 20h20L12 3zM12 10v5M12 18.2v.3',
  shield: 'M12 3l8 3v6c0 4.5-3.2 7.7-8 9-4.8-1.3-8-4.5-8-9V6l8-3zM9 12l2 2 4-4',
  refresh: 'M21 12a9 9 0 11-2.6-6.4M21 3v6h-6',
  close: 'M6 6l12 12M18 6L6 18',
  external: 'M14 4h6v6M20 4L10 14M20 14v6H4V4h6',
  fingerprint: 'M12 11a3 3 0 013 3c0 2-.5 4-1 5M9 14c0 3-.5 5-1.5 6.5M5.5 10a7 7 0 0113 0c0 3-.3 5.5-1 8M12 8a6 6 0 00-6 6c0 2.5-.5 4.5-1.5 6',
};

const ASSET_LOGOS: Record<string, string> = {
  BTC: btcLogo, LTC: ltcLogo, ETH: ethLogo, BNB: bnbLogo,
  POL: polLogo, MATIC: polLogo, SOL: solLogo, TRX: trxLogo, USDT: usdtLogo,
};

const NETWORK_BADGE: Record<string, string> = {
  ethereum: 'ERC-20', bnb: 'BEP-20', polygon: 'Polygon',
  sepolia: 'Sepolia', 'bsc-testnet': 'BSC Testnet',
};

function AssetLogo({ asset }: { asset: PortfolioAsset }) {
  const logo = ASSET_LOGOS[asset.symbol.toUpperCase()];
  const badge = asset.kind === 'token' ? NETWORK_BADGE[asset.network_id] : undefined;
  return (
    <span className="asset-logo-wrap" aria-hidden="true">
      {logo ? (
        <img className="asset-logo" src={logo} alt="" width={44} height={44} />
      ) : (
        <span className="asset-logo asset-logo-fallback">
          {asset.symbol.replace(/[^A-Za-z0-9]/g, '').slice(0, 2).toUpperCase() || '?'}
        </span>
      )}
      {badge ? <span className="asset-net-badge">{badge}</span> : null}
    </span>
  );
}

function Logo() {
  return (
    <svg className="logo" viewBox="0 0 48 48" aria-hidden="true">
      <circle cx="24" cy="24" r="19" fill="none" stroke="#FF842E" strokeWidth="2.4"
        strokeDasharray="86 34" strokeLinecap="round" transform="rotate(-35 24 24)" />
      <circle cx="24" cy="24" r="11.5" fill="none" stroke="rgba(255,170,100,.55)" strokeWidth="1.6" />
      <circle cx="24" cy="24" r="5" fill="#FF842E" />
      <circle cx="39" cy="13" r="3" fill="#FFAA64" />
    </svg>
  );
}

function Header({ sub, pill }: { sub: string; pill?: string }) {
  return (
    <header className="top">
      <Logo />
      <div>
        <h1>NEXORA <span>Wallet</span></h1>
        <p>{sub}</p>
      </div>
      {pill ? <span className="pill">{pill}</span> : null}
    </header>
  );
}

function CopyButton({ text, label }: { text: string; label: string }) {
  const [state, setState] = useState<'idle' | 'ok' | 'fail'>('idle');
  return (
    <button
      type="button"
      className="btn small ghost"
      aria-label={label}
      onClick={async (e) => {
        e.stopPropagation();
        const ok = await copyText(text);
        setState(ok ? 'ok' : 'fail');
        window.setTimeout(() => setState('idle'), 2000);
      }}
    >
      <Icon d={state === 'ok' ? ICONS.check : ICONS.copy} />
      {state === 'ok' ? 'Tersalin' : state === 'fail' ? 'Gagal menyalin' : 'Salin'}
    </button>
  );
}

function Warning({ children }: { children: React.ReactNode }) {
  return (
    <div className="warn-box" role="alert">
      <Icon d={ICONS.alert} />
      <div>{children}</div>
    </div>
  );
}

function KvRow({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="kv-row">
      <span className="kv-label">{label}</span>
      <span className="kv-value">{children}</span>
    </div>
  );
}

function RelayUrlForm({
  relayUrl,
  onSaved,
}: {
  relayUrl: string;
  onSaved: (url: string) => void | Promise<void>;
}) {
  const [url, setUrl] = useState(relayUrl);
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState('');
  const [error, setError] = useState('');
  return (
    <div>
      <label className="field">
        <span>URL relay MCP</span>
        <input
          type="url"
          inputMode="url"
          autoCapitalize="none"
          autoCorrect="off"
          spellCheck={false}
          value={url}
          onChange={(e) => { setUrl(e.target.value); setMsg(''); setError(''); }}
          placeholder="https://…/mcp"
        />
      </label>
      {error ? <p className="error">{error}</p> : null}
      {msg ? <p className="ok-text">{msg}</p> : null}
      <button
        type="button"
        className="btn primary block"
        disabled={busy || !url.trim() || url.trim() === relayUrl}
        onClick={async () => {
          setBusy(true); setError(''); setMsg('');
          try {
            await bridge.setRelayUrl(url.trim());
            await onSaved(url.trim());
            setMsg('URL relay tersimpan di perangkat.');
          } catch (e) {
            setError(errText(e));
          } finally {
            setBusy(false);
          }
        }}
      >
        {busy ? 'Menyimpan…' : 'Simpan URL Relay'}
      </button>
    </div>
  );
}

export default function App() {
  const [phase, setPhase] = useState<Phase>('loading');
  const [status, setStatus] = useState<WalletStatus | null>(null);
  const [addresses, setAddresses] = useState<Address[]>([]);
  const [settings, setSettings] = useState<WalletSettings | null>(null);
  const [page, setPage] = useState<Page>('dashboard');
  const [loadError, setLoadError] = useState('');
  const [lockNotice, setLockNotice] = useState('');
  const [portfolio, setPortfolio] = useState<Portfolio | null>(null);
  const [portfolioBusy, setPortfolioBusy] = useState(false);
  const [portfolioError, setPortfolioError] = useState('');
  const [history, setHistory] = useState<HistoryTx[]>([]);
  const [historyBusy, setHistoryBusy] = useState(false);
  const [historyError, setHistoryError] = useState('');
  const [selectedAsset, setSelectedAsset] = useState<PortfolioAsset | null>(null);
  const [sendPrefill, setSendPrefill] = useState<SendPrefill | null>(null);

  const relayUrl = settings?.relay_url ?? status?.relay_url ?? '';
  const autoLockMinutes = settings?.auto_lock_minutes ?? status?.auto_lock_minutes ?? 5;

  const refreshPortfolio = useCallback(async () => {
    setPortfolioBusy(true);
    setPortfolioError('');
    try {
      setPortfolio(await bridge.getPortfolio());
    } catch (e) {
      setPortfolioError(errText(e));
    } finally {
      setPortfolioBusy(false);
    }
  }, []);

  const refreshHistory = useCallback(async (fromChain: boolean) => {
    setHistoryBusy(true);
    setHistoryError('');
    try {
      const res = fromChain ? await bridge.refreshHistory() : await bridge.getHistory();
      setHistory(res.transactions);
    } catch (e) {
      setHistoryError(errText(e));
    } finally {
      setHistoryBusy(false);
    }
  }, []);

  const refreshAddresses = useCallback(async () => {
    const { addresses: addrs } = await bridge.getAddresses();
    setAddresses(addrs);
  }, []);

  const lockNow = useCallback(async (reason?: string) => {
    try {
      await bridge.lock();
    } catch {
      // UI tetap dikunci demi keamanan walau native gagal merespons.
    }
    setAddresses([]);
    setPortfolio(null);
    setHistory([]);
    setSelectedAsset(null);
    setSendPrefill(null);
    setPage('dashboard');
    setLockNotice(reason || '');
    setPhase('unlock');
  }, []);

  const lockNowRef = useRef(lockNow);
  lockNowRef.current = lockNow;

  const enterMain = useCallback(
    async (addrs: Address[]) => {
      setAddresses(addrs);
      setLockNotice('');
      setPage('dashboard');
      setPhase('main');
      try {
        setSettings(await bridge.getSettings());
      } catch {
        // Nilai dari status awal tetap dipakai.
      }
      void refreshPortfolio();
      void refreshHistory(false);
    },
    [refreshHistory, refreshPortfolio],
  );

  const loadStatus = useCallback(async () => {
    if (!isNative) {
      setPhase('browser');
      return;
    }
    setPhase('loading');
    setLoadError('');
    try {
      const s = await bridge.status();
      setStatus(s);
      if (!s.vault_exists) {
        setPhase('onboarding');
      } else if (s.locked) {
        setPhase('unlock');
      } else {
        const { addresses: addrs } = await bridge.getAddresses();
        await enterMain(addrs);
      }
    } catch (e) {
      setLoadError(errText(e));
      setPhase('error');
    }
  }, [enterMain]);

  useEffect(() => {
    void loadStatus();
  }, [loadStatus]);

  // Auto-lock: kunci setelah idle sesuai pengaturan native.
  // Timer direset pada interaksi pointer/key.
  useEffect(() => {
    if (phase !== 'main' || autoLockMinutes <= 0) return;
    let timer = 0;
    const arm = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        void lockNowRef.current('Wallet dikunci otomatis karena tidak ada aktivitas.');
      }, autoLockMinutes * 60_000);
    };
    arm();
    window.addEventListener('pointerdown', arm);
    window.addEventListener('keydown', arm);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener('pointerdown', arm);
      window.removeEventListener('keydown', arm);
    };
  }, [phase, autoLockMinutes]);

  const openSend = useCallback((prefill: Omit<SendPrefill, 'nonce'> | null) => {
    setSendPrefill(prefill ? { ...prefill, nonce: Date.now() } : null);
    setSelectedAsset(null);
    setPage('send');
  }, []);

  const onTxExecuted = useCallback(() => {
    void refreshPortfolio();
    void refreshHistory(true);
  }, [refreshHistory, refreshPortfolio]);

  if (phase === 'loading') {
    return (
      <div className="app">
        <Header sub="Dompet non-custodial multi-chain" />
        <div className="card center">
          <div className="spinner" aria-label="Memuat" />
          <p className="muted">Memeriksa status vault…</p>
        </div>
      </div>
    );
  }

  if (phase === 'browser') {
    return (
      <div className="app">
        <Header sub="Dompet non-custodial multi-chain" pill={`v${APP_VERSION}`} />
        <div className="card">
          <h2>Butuh Aplikasi Android</h2>
          <p>
            NEXORA Wallet menyimpan kunci secara lokal di perangkat dan hanya berjalan
            di aplikasi Android. Mode browser ini tidak menampilkan wallet contoh
            atau data palsu apa pun.
          </p>
          <p className="muted">
            Pasang APK NEXORA Wallet di ponsel, lalu buat atau impor wallet dari sana.
            Frasa pemulihan dan kunci privat tidak pernah meninggalkan perangkat.
          </p>
        </div>
        <Warning>
          Jangan pernah memasukkan frasa pemulihan ke situs web mana pun, termasuk
          yang mengaku sebagai NEXORA Wallet.
        </Warning>
      </div>
    );
  }

  if (phase === 'error') {
    return (
      <div className="app">
        <Header sub="Dompet non-custodial multi-chain" pill={`v${APP_VERSION}`} />
        <div className="card">
          <h2>Gagal Memuat Status</h2>
          <p className="error">{loadError}</p>
          <button type="button" className="btn primary block" onClick={() => void loadStatus()}>
            Coba Lagi
          </button>
        </div>
      </div>
    );
  }

  if (phase === 'onboarding') {
    return <Onboarding onDone={(addrs) => void enterMain(addrs)} />;
  }

  if (phase === 'unlock') {
    return (
      <Unlock
        notice={lockNotice}
        onDone={(addrs) => void enterMain(addrs)}
      />
    );
  }

  const navPage: Page = page === 'history' ? 'dashboard' : page;

  return (
    <div className="app">
      <Header sub="Dompet non-custodial multi-chain" pill={`v${APP_VERSION}`} />
      <div key={page} className="page-enter">
      {page === 'dashboard' && (
        <Dashboard
          portfolio={portfolio}
          portfolioBusy={portfolioBusy}
          portfolioError={portfolioError}
          onRefreshPortfolio={() => void refreshPortfolio()}
          history={history}
          historyBusy={historyBusy}
          historyError={historyError}
          onRefreshHistory={() => void refreshHistory(true)}
          onOpenHistory={() => setPage('history')}
          onTapAsset={setSelectedAsset}
        />
      )}
      {page === 'assets' && (
        <Assets
          addresses={addresses}
          portfolio={portfolio}
          portfolioBusy={portfolioBusy}
          portfolioError={portfolioError}
          onRefreshPortfolio={() => void refreshPortfolio()}
          onTapAsset={setSelectedAsset}
          onSendToken={(networkId, contract, symbol) =>
            openSend({ network_id: networkId, contract_address: contract, symbol })
          }
        />
      )}
      {page === 'send' && (
        <SendPage
          key={sendPrefill ? `prefill-${sendPrefill.nonce}` : 'send'}
          portfolio={portfolio}
          prefill={sendPrefill}
          onExecuted={onTxExecuted}
        />
      )}
      {page === 'swap' && <SwapPage onExecuted={onTxExecuted} />}
      {page === 'ai' && (
        <AiAssistant
          relayUrl={relayUrl}
          onRelaySaved={(url) =>
            setSettings((prev) => (prev ? { ...prev, relay_url: url } : prev))
          }
          onReviewDraft={(draft) =>
            openSend({
              network_id: draft.network_id,
              contract_address: null,
              symbol: draft.symbol,
              to: draft.to,
              amount: draft.amount,
              note: draft.note,
            })
          }
        />
      )}
      {page === 'settings' && (
        <Settings
          settings={settings}
          relayUrl={relayUrl}
          autoLockMinutes={autoLockMinutes}
          onSettingsChange={(patch) =>
            setSettings((prev) =>
              prev
                ? { ...prev, ...patch }
                : {
                    relay_url: relayUrl,
                    auto_lock_minutes: autoLockMinutes,
                    rpc_urls: {},
                    testnets_enabled: false,
                    ...patch,
                  },
            )
          }
          onTestnetsChanged={async () => {
            await refreshAddresses();
            await refreshPortfolio();
          }}
          onLock={() => void lockNow('Wallet dikunci manual.')}
        />
      )}
      {page === 'history' && (
        <HistoryPage
          history={history}
          historyBusy={historyBusy}
          historyError={historyError}
          onRefresh={() => void refreshHistory(true)}
          onBack={() => setPage('dashboard')}
        />
      )}
      </div>
      {selectedAsset ? (
        <AssetDetailModal
          asset={selectedAsset}
          onClose={() => setSelectedAsset(null)}
          onSend={() =>
            openSend({
              network_id: selectedAsset.network_id,
              contract_address: selectedAsset.contract_address,
              symbol: selectedAsset.symbol,
            })
          }
        />
      ) : null}
      <nav className="bottom-nav" aria-label="Navigasi utama">
        {(
          [
            ['dashboard', 'Beranda', ICONS.dashboard],
            ['assets', 'Aset', ICONS.assets],
            ['send', 'Kirim', ICONS.send],
            ['swap', 'Swap', ICONS.swap],
            ['ai', 'AI', ICONS.ai],
            ['settings', 'Pengaturan', ICONS.settings],
          ] as [Page, string, string][]
        ).map(([id, label, icon]) => (
          <button
            key={id}
            type="button"
            className={navPage === id ? 'nav-btn active' : 'nav-btn'}
            aria-current={navPage === id ? 'page' : undefined}
            onClick={() => {
              if (id === 'send') setSendPrefill(null);
              setPage(id);
            }}
          >
            <Icon d={icon} />
            <span>{label}</span>
          </button>
        ))}
      </nav>
    </div>
  );
}

function Onboarding({ onDone }: { onDone: (addrs: Address[]) => void }) {
  const [step, setStep] = useState<OnboardingStep>('choose');
  const [wordCount, setWordCount] = useState<12 | 24>(12);
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  // Mnemonic hasil pembuatan: hanya di memori, ditampilkan sekali, lalu dibersihkan.
  const [mnemonic, setMnemonic] = useState('');
  const [pendingAddresses, setPendingAddresses] = useState<Address[]>([]);
  const [recorded, setRecorded] = useState(false);
  // Konfirmasi backup: chip kata teracak diketuk untuk mengurutkan frasa.
  const [chipOrder, setChipOrder] = useState<number[]>([]);
  const [picked, setPicked] = useState<number[]>([]);
  // Impor: slot kata dengan saran BIP-39, tanpa ketik manual penuh.
  const [importCount, setImportCount] = useState<12 | 24>(12);
  const [slots, setSlots] = useState<string[]>(() => Array(12).fill(''));
  const [activeSlot, setActiveSlot] = useState(0);
  const [showPaste, setShowPaste] = useState(false);
  const [pasteText, setPasteText] = useState('');
  const slotRefs = useRef<(HTMLInputElement | null)[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  const passwordError =
    password.length > 0 && password.length < 8
      ? 'Kata sandi minimal 8 karakter.'
      : confirm.length > 0 && confirm !== password
        ? 'Konfirmasi kata sandi tidak sama.'
        : '';
  const passwordValid = password.length >= 8 && confirm === password;

  const mnemonicWords = mnemonic.split(/\s+/).filter(Boolean);
  const pickedWords = picked.map((i) => mnemonicWords[i]);
  const orderDone = picked.length === mnemonicWords.length && mnemonicWords.length > 0;
  const orderCorrect = orderDone && isOrderCorrect(pickedWords, mnemonicWords);
  const prefixOk = correctPrefixLength(pickedWords, mnemonicWords);

  const filledSlots = slots.filter((w) => w.trim()).length;
  const unknownSlots = slots
    .map((w, i) => (w.trim() && !isKnownWord(w) ? i : -1))
    .filter((i) => i >= 0);
  const importReady =
    filledSlots === importCount && unknownSlots.length === 0 && passwordValid;
  const suggestions =
    activeSlot >= 0 && slots[activeSlot] && !isKnownWord(slots[activeSlot])
      ? suggestWords(slots[activeSlot])
      : activeSlot >= 0 && slots[activeSlot]
        ? suggestWords(slots[activeSlot]).filter((w) => w !== slots[activeSlot])
        : [];

  const resetForm = () => {
    setPassword('');
    setConfirm('');
    setSlots(Array(importCount).fill(''));
    setActiveSlot(0);
    setPasteText('');
    setShowPaste(false);
    setPicked([]);
    setError('');
  };

  const create = async () => {
    setBusy(true); setError('');
    try {
      const res = await bridge.createWallet(password, wordCount);
      setMnemonic(res.mnemonic);
      setPendingAddresses(res.addresses);
      setPassword('');
      setConfirm('');
      setRecorded(false);
      setPicked([]);
      setStep('mnemonic');
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy(false);
    }
  };

  const startConfirm = () => {
    setChipOrder(shuffledIndices(mnemonicWords.length));
    setPicked([]);
    setStep('confirm');
  };

  const toggleChip = (idx: number) => {
    setPicked((prev) =>
      prev.includes(idx) ? prev.filter((i) => i !== idx) : [...prev, idx],
    );
  };

  const finishCreate = () => {
    const addrs = pendingAddresses;
    setMnemonic('');
    setPendingAddresses([]);
    setPicked([]);
    setChipOrder([]);
    onDone(addrs);
  };

  const setImportWordCount = (n: 12 | 24) => {
    setImportCount(n);
    setSlots(Array(n).fill(''));
    setActiveSlot(0);
    setError('');
  };

  const focusSlot = (i: number) => {
    setActiveSlot(i);
    requestAnimationFrame(() => slotRefs.current[i]?.focus());
  };

  /** Isi slot mulai dari `from` dengan kata-kata (hasil tempel / ketik banyak kata). */
  const fillSlots = (from: number, words: string[]) => {
    setSlots((prev) => {
      const next = [...prev];
      words.slice(0, importCount - from).forEach((w, k) => {
        next[from + k] = w;
      });
      return next;
    });
    const nextEmpty = Math.min(from + words.length, importCount - 1);
    focusSlot(nextEmpty);
  };

  const onSlotChange = (i: number, value: string) => {
    const words = splitPhrase(value);
    if (words.length > 1 || /\s/.test(value.trim())) {
      // Menempel frasa utuh (atau mengetik lalu spasi): pecah ke slot-slot.
      if (words.length > 0) fillSlots(i, words);
      return;
    }
    const clean = value.toLowerCase().replace(/[^a-z]/g, '');
    setSlots((prev) => {
      const next = [...prev];
      next[i] = clean;
      return next;
    });
  };

  const pickSuggestion = (word: string) => {
    setSlots((prev) => {
      const next = [...prev];
      next[activeSlot] = word;
      return next;
    });
    if (activeSlot < importCount - 1) focusSlot(activeSlot + 1);
  };

  const applyPaste = () => {
    const words = splitPhrase(pasteText);
    if (words.length === 0) return;
    if (words.length === 24 && importCount === 12) setImportCount(24);
    if (words.length === 12 && importCount === 24) setImportCount(12);
    const count = words.length === 24 ? 24 : words.length === 12 ? 12 : importCount;
    setSlots(() => {
      const next = Array(count).fill('');
      words.slice(0, count).forEach((w, k) => { next[k] = w; });
      return next;
    });
    setPasteText('');
    setShowPaste(false);
    setError(
      words.length !== 12 && words.length !== 24
        ? `Tempelan berisi ${words.length} kata; frasa pemulihan harus 12 atau 24 kata. Periksa lagi tempelannya.`
        : '',
    );
  };

  const importWallet = async () => {
    setBusy(true); setError('');
    try {
      const res = await bridge.importWallet(slots.join(' '), password);
      setSlots(Array(importCount).fill(''));
      setPassword('');
      setConfirm('');
      onDone(res.addresses);
    } catch (e) {
      const msg = errText(e);
      setError(
        /frasa|mnemonic|checksum|kata/i.test(msg)
          ? 'Frasa pemulihan tidak cocok: ada kata yang salah eja atau urutannya keliru. Periksa lagi catatanmu, lalu coba lagi.'
          : msg,
      );
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="app">
      <Header sub="Dompet non-custodial multi-chain" pill={`v${APP_VERSION}`} />

      {step === 'choose' && (
        <>
          <div className="card page-enter">
            <h2>Belum Ada Wallet</h2>
            <p>
              Buat wallet baru atau impor frasa pemulihan yang sudah ada. Kunci privat
              dan frasa pemulihan dibuat serta disimpan terenkripsi hanya di perangkat
              ini — tidak dikirim ke server mana pun.
            </p>
          </div>
          <Warning>
            Gunakan testnet terlebih dahulu dan jangan simpan aset dalam jumlah besar.
            Aplikasi ini belum diaudit keamanan secara independen.
          </Warning>
          <button type="button" className="btn primary block big" onClick={() => { resetForm(); setStep('create'); }}>
            Buat Wallet Baru
          </button>
          <button type="button" className="btn ghost block big" onClick={() => { resetForm(); setStep('import'); }}>
            Impor Frasa Pemulihan
          </button>
        </>
      )}

      {step === 'create' && (
        <div className="card page-enter">
          <h2>Buat Wallet Baru</h2>
          <span className="field-label">Jumlah kata frasa pemulihan</span>
          <div className="segmented" role="group" aria-label="Jumlah kata">
            {([12, 24] as const).map((n) => (
              <button
                key={n}
                type="button"
                className={wordCount === n ? 'seg active' : 'seg'}
                aria-pressed={wordCount === n}
                onClick={() => setWordCount(n)}
              >
                {n} kata
              </button>
            ))}
          </div>
          <label className="field">
            <span>Kata sandi vault (minimal 8 karakter)</span>
            <input type="password" autoComplete="new-password" value={password}
              onChange={(e) => setPassword(e.target.value)} />
          </label>
          <label className="field">
            <span>Konfirmasi kata sandi</span>
            <input type="password" autoComplete="new-password" value={confirm}
              onChange={(e) => setConfirm(e.target.value)} />
          </label>
          {passwordError ? <p className="error">{passwordError}</p> : null}
          {error ? <p className="error">{error}</p> : null}
          <button type="button" className="btn primary block" disabled={busy || !passwordValid}
            onClick={() => void create()}>
            {busy ? 'Membuat wallet…' : 'Buat Wallet'}
          </button>
          <button type="button" className="btn ghost block" disabled={busy}
            onClick={() => { resetForm(); setStep('choose'); }}>
            Kembali
          </button>
        </div>
      )}

      {step === 'mnemonic' && (
        <div className="card page-enter">
          <h2>Frasa Pemulihan — Tampilkan Sekali</h2>
          <Warning>
            Tulis frasa ini di kertas dan simpan offline di tempat aman. Siapa pun yang
            memiliki frasa ini menguasai seluruh aset. Jangan difoto, jangan disimpan
            di cloud/chat, dan jangan dimasukkan ke situs mana pun. Frasa ini tidak
            akan ditampilkan lagi.
          </Warning>
          <ol className="mnemonic-grid">
            {mnemonicWords.map((word, i) => (
              <li key={i} style={{ animationDelay: `${i * 45}ms` }}>
                <span>{i + 1}</span>{word}
              </li>
            ))}
          </ol>
          <label className="check-row">
            <input type="checkbox" checked={recorded}
              onChange={(e) => setRecorded(e.target.checked)} />
            <span>Saya sudah mencatat frasa pemulihan secara offline dan memahami frasa ini tidak bisa dipulihkan jika hilang.</span>
          </label>
          <button
            type="button"
            className="btn primary block"
            disabled={!recorded}
            onClick={startConfirm}
          >
            Sudah Dicatat, Verifikasi Urutan
          </button>
        </div>
      )}

      {step === 'confirm' && (
        <div className="card page-enter">
          <h2>Urutkan Frasa Pemulihanmu</h2>
          <p>
            Ketuk kata-kata di bawah sesuai urutan frasa yang baru kamu catat,
            dari kata pertama sampai terakhir. Salah ketuk? Ketuk lagi katanya
            untuk membatalkan. Tidak perlu mengetik apa pun.
          </p>
          <div className="phrase-slots" aria-label="Urutan kata yang dipilih">
            {mnemonicWords.map((_, i) => (
              <button
                key={i}
                type="button"
                className={
                  picked[i] !== undefined
                    ? i < prefixOk
                      ? 'phrase-slot filled ok'
                      : 'phrase-slot filled'
                    : 'phrase-slot'
                }
                disabled={picked[i] === undefined}
                onClick={() => toggleChip(picked[i])}
                aria-label={
                  picked[i] !== undefined
                    ? `Kata ke-${i + 1}: ${pickedWords[i]}, ketuk untuk membatalkan`
                    : `Slot kata ke-${i + 1} masih kosong`
                }
              >
                <span>{i + 1}</span>
                {pickedWords[i] ?? '····'}
              </button>
            ))}
          </div>
          <div className="chip-pool" aria-label="Pilihan kata teracak">
            {chipOrder.map((idx) => (
              <button
                key={idx}
                type="button"
                className={picked.includes(idx) ? 'word-chip picked' : 'word-chip'}
                aria-pressed={picked.includes(idx)}
                onClick={() => toggleChip(idx)}
              >
                {mnemonicWords[idx]}
              </button>
            ))}
          </div>
          {orderCorrect ? (
            <p className="ok-text">Urutan benar. Catatan frasamu terverifikasi.</p>
          ) : orderDone ? (
            <p className="error">
              Urutannya belum sama dengan frasa yang ditampilkan. Periksa catatanmu,
              lalu ketuk kata yang keliru untuk membatalkan, atau ulangi dari awal.
            </p>
          ) : picked.length > prefixOk ? (
            <p className="warn-text">
              Kata ke-{prefixOk + 1} sepertinya belum tepat. Cek lagi catatanmu,
              atau ketuk kata itu untuk membatalkannya.
            </p>
          ) : picked.length > 0 ? (
            <p className="muted small-text">
              {picked.length} dari {mnemonicWords.length} kata terurut. Lanjutkan.
            </p>
          ) : null}
          <div className="btn-row">
            <button type="button" className="btn ghost" disabled={picked.length === 0}
              onClick={() => setPicked((prev) => prev.slice(0, -1))}>
              Hapus Terakhir
            </button>
            <button type="button" className="btn ghost" disabled={picked.length === 0}
              onClick={() => setPicked([])}>
              Ulangi
            </button>
          </div>
          <button
            type="button"
            className="btn primary block"
            disabled={!orderCorrect}
            onClick={finishCreate}
          >
            Lanjut ke Wallet
          </button>
          <button type="button" className="btn ghost block"
            onClick={() => { setPicked([]); setStep('mnemonic'); }}>
            Lihat Lagi Frasanya
          </button>
        </div>
      )}

      {step === 'import' && (
        <div className="card page-enter">
          <h2>Impor Frasa Pemulihan</h2>
          <Warning>
            Hanya impor frasa milikmu sendiri di perangkat ini. Jangan pernah
            memasukkan frasa pemulihan ke situs web atau aplikasi lain yang tidak
            kamu percaya.
          </Warning>
          <span className="field-label">Jumlah kata frasa dari dompet lamamu</span>
          <div className="segmented" role="group" aria-label="Jumlah kata impor">
            {([12, 24] as const).map((n) => (
              <button
                key={n}
                type="button"
                className={importCount === n ? 'seg active' : 'seg'}
                aria-pressed={importCount === n}
                onClick={() => setImportWordCount(n)}
              >
                {n} kata
              </button>
            ))}
          </div>
          <p className="muted small-text">
            Ketuk slot, ketik beberapa huruf awal, lalu ketuk kata yang disarankan.
            Tidak perlu mengetik kata secara penuh. {filledSlots}/{importCount} kata terisi.
          </p>
          <div className="slot-grid">
            {slots.map((word, i) => (
              <label
                key={i}
                className={
                  'slot-field' +
                  (word && !isKnownWord(word) ? ' invalid' : '') +
                  (word && isKnownWord(word) ? ' valid' : '')
                }
              >
                <span>{i + 1}</span>
                <input
                  ref={(el) => { slotRefs.current[i] = el; }}
                  value={word}
                  autoCapitalize="none"
                  autoCorrect="off"
                  autoComplete="off"
                  spellCheck={false}
                  placeholder={`kata ${i + 1}`}
                  aria-label={`Kata ke-${i + 1}`}
                  onFocus={() => setActiveSlot(i)}
                  onChange={(e) => onSlotChange(i, e.target.value)}
                />
              </label>
            ))}
          </div>
          {suggestions.length > 0 ? (
            <div className="suggest-row" aria-label="Saran kata">
              {suggestions.map((w) => (
                <button key={w} type="button" className="word-chip suggest"
                  onClick={() => pickSuggestion(w)}>
                  {w}
                </button>
              ))}
            </div>
          ) : null}
          {unknownSlots.length > 0 ? (
            <p className="error">
              Kata nomor {unknownSlots.map((i) => i + 1).join(', ')} tidak dikenal
              dalam daftar kata frasa pemulihan. Periksa ejaannya atau ketuk saran
              kata yang muncul.
            </p>
          ) : null}
          {!showPaste ? (
            <button type="button" className="btn ghost block"
              onClick={() => setShowPaste(true)}>
              Tempel Frasa Utuh
            </button>
          ) : (
            <div className="paste-box">
              <p className="warn-text">
                Hati-hati: frasa di clipboard bisa dibaca aplikasi lain. Setelah
                impor berhasil, kosongkan clipboard-mu.
              </p>
              <label className="field">
                <span>Tempel frasa 12 atau 24 kata, otomatis terpecah ke slot</span>
                <textarea rows={3} autoCapitalize="none" autoCorrect="off" spellCheck={false}
                  value={pasteText} onChange={(e) => setPasteText(e.target.value)}
                  placeholder="kata1 kata2 kata3 …" />
              </label>
              <div className="btn-row">
                <button type="button" className="btn primary" disabled={!pasteText.trim()}
                  onClick={applyPaste}>
                  Isi ke Slot
                </button>
                <button type="button" className="btn ghost"
                  onClick={() => { setPasteText(''); setShowPaste(false); }}>
                  Batal
                </button>
              </div>
            </div>
          )}
          <label className="field">
            <span>Kata sandi vault baru (minimal 8 karakter)</span>
            <input type="password" autoComplete="new-password" value={password}
              onChange={(e) => setPassword(e.target.value)} />
          </label>
          <label className="field">
            <span>Konfirmasi kata sandi</span>
            <input type="password" autoComplete="new-password" value={confirm}
              onChange={(e) => setConfirm(e.target.value)} />
          </label>
          {passwordError ? <p className="error">{passwordError}</p> : null}
          {error ? <p className="error">{error}</p> : null}
          <button type="button" className="btn primary block"
            disabled={busy || !importReady}
            onClick={() => void importWallet()}>
            {busy ? 'Mengimpor…' : 'Impor Wallet'}
          </button>
          <button type="button" className="btn ghost block" disabled={busy}
            onClick={() => { resetForm(); setStep('choose'); }}>
            Kembali
          </button>
        </div>
      )}
    </div>
  );
}

function Unlock({ notice, onDone }: { notice: string; onDone: (addrs: Address[]) => void }) {
  const [password, setPassword] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [biometric, setBiometric] = useState<BiometricStatus | null>(null);
  const [bioBusy, setBioBusy] = useState(false);

  useEffect(() => {
    let alive = true;
    bridge.biometricStatus()
      .then((s) => { if (alive) setBiometric(s); })
      .catch(() => { if (alive) setBiometric({ available: false, enabled: false }); });
    return () => { alive = false; };
  }, []);

  const submit = async () => {
    setBusy(true); setError('');
    try {
      const res = await bridge.unlock(password);
      setPassword('');
      onDone(res.addresses);
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy(false);
    }
  };

  const submitBiometric = async () => {
    setBioBusy(true); setError('');
    try {
      const res = await bridge.biometricUnlock();
      onDone(res.addresses);
    } catch (e) {
      setError(errText(e));
    } finally {
      setBioBusy(false);
    }
  };

  return (
    <div className="app">
      <Header sub="Dompet non-custodial multi-chain" pill="Terkunci" />
      <div className="card">
        <div className="lock-badge"><Icon d={ICONS.lock} /></div>
        <h2 className="center-text">Vault Terkunci</h2>
        {notice ? <p className="muted center-text">{notice}</p> : null}
        {biometric?.available && biometric.enabled ? (
          <button type="button" className="btn primary block big" disabled={bioBusy || busy}
            onClick={() => void submitBiometric()}>
            <Icon d={ICONS.fingerprint} />
            {bioBusy ? 'Menunggu biometrik…' : 'Unlock Biometrik'}
          </button>
        ) : null}
        <label className="field">
          <span>Kata sandi vault</span>
          <input
            type="password"
            autoComplete="current-password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            onKeyDown={(e) => { if (e.key === 'Enter' && password && !busy) void submit(); }}
          />
        </label>
        {error ? <p className="error">{error}</p> : null}
        <button type="button" className="btn primary block" disabled={busy || bioBusy || !password}
          onClick={() => void submit()}>
          {busy ? 'Membuka…' : 'Buka Wallet'}
        </button>
        <p className="muted small-text">
          Lupa kata sandi? Vault tidak bisa dibuka tanpa kata sandi. Satu-satunya jalan
          adalah mengimpor ulang frasa pemulihan. NEXORA tidak menyimpan salinan kunci
          atau kata sandimu.
        </p>
      </div>
    </div>
  );
}

function AssetRow({
  asset,
  index = 0,
  loading = false,
  onTap,
}: {
  asset: PortfolioAsset;
  index?: number;
  loading?: boolean;
  onTap: (asset: PortfolioAsset) => void;
}) {
  return (
    <button type="button"
      className={loading ? 'asset-card loading' : 'asset-card'}
      style={{ animationDelay: `${Math.min(index, 12) * 55}ms` }}
      onClick={() => onTap(asset)}
      aria-label={`${asset.symbol} ${asset.name}, ketuk untuk QR terima dan kirim`}>
      <AssetLogo asset={asset} />
      <span className="asset-card-main">
        <span className="asset-card-name">
          {asset.name}
          <span className="asset-card-symbol">{asset.symbol}</span>
        </span>
        <span className="muted small-text block-text">
          {asset.network_name || networkLabel(asset.network_id)}
          {asset.kind === 'token' ? ' · Token' : ' · Native'}
        </span>
        {asset.error ? (
          <span className="error small-text block-text">{sanitizeErrorText(asset.error)}</span>
        ) : null}
      </span>
      <span className="asset-card-side">
        <span className={asset.balance_display ? 'balance real' : 'balance'}>
          {asset.balance_display ?? '—'}
        </span>
        <span className="muted small-text">{fmtUsd(asset.usd_value)}</span>
      </span>
    </button>
  );
}

function AssetDetailModal({
  asset,
  onClose,
  onSend,
}: {
  asset: PortfolioAsset;
  onClose: () => void;
  onSend: () => void;
}) {
  const [qr, setQr] = useState('');
  const [qrError, setQrError] = useState('');

  useEffect(() => {
    let alive = true;
    QRCode.toDataURL(asset.address, { width: 264, margin: 2 })
      .then((url) => { if (alive) setQr(url); })
      .catch((e) => { if (alive) setQrError(errText(e)); });
    return () => { alive = false; };
  }, [asset.address]);

  return (
    <div className="modal-overlay" role="dialog" aria-modal="true"
      aria-label={`Detail ${asset.symbol}`} onClick={onClose}>
      <div className="modal-card" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <div>
            <div className="row-title">
              {asset.symbol} <span className="muted">· {asset.name}</span>
            </div>
            <div className="muted small-text">
              Jaringan: {asset.network_name || networkLabel(asset.network_id)}
            </div>
          </div>
          <button type="button" className="icon-btn" aria-label="Tutup detail aset" onClick={onClose}>
            <Icon d={ICONS.close} />
          </button>
        </div>

        <div className="center-text">
          <div className="balance real big-balance">
            {asset.balance_display ?? '—'} {asset.symbol}
          </div>
          <div className="muted">{fmtUsd(asset.usd_value)}</div>
          {asset.error ? <p className="error">{sanitizeErrorText(asset.error)}</p> : null}
        </div>

        <h3 className="subhead">Terima {asset.symbol}</h3>
        <div className="qr-wrap">
          {qr ? (
            <img className="qr-img" src={qr} alt={`QR alamat terima ${asset.symbol} di ${asset.network_name}`} />
          ) : qrError ? (
            <p className="error">QR gagal dibuat: {qrError}</p>
          ) : (
            <div className="spinner" aria-label="Membuat QR" />
          )}
        </div>
        <div className="mono break address-box">{asset.address}</div>
        <div className="btn-row">
          <CopyButton text={asset.address} label={`Salin alamat terima ${asset.symbol}`} />
        </div>
        {asset.contract_address ? (
          <>
            <p className="muted small-text">Contract token:</p>
            <div className="mono break address-box">{asset.contract_address}</div>
            <div className="btn-row">
              <CopyButton text={asset.contract_address} label="Salin alamat contract" />
            </div>
          </>
        ) : null}
        <Warning>
          Hanya kirim {asset.symbol} lewat jaringan{' '}
          {asset.network_name || networkLabel(asset.network_id)} ke alamat ini.
          Mengirim lewat jaringan lain dapat menyebabkan aset hilang permanen dan
          tidak bisa dipulihkan.
        </Warning>
        <button type="button" className="btn primary block big" onClick={onSend}>
          <Icon d={ICONS.send} /> Kirim {asset.symbol}
        </button>
        <button type="button" className="btn ghost block" onClick={onClose}>
          Tutup
        </button>
      </div>
    </div>
  );
}

function HistoryList({ transactions, limit }: { transactions: HistoryTx[]; limit?: number }) {
  const rows = limit ? transactions.slice(0, limit) : transactions;
  if (rows.length === 0) {
    return <p className="muted">Belum ada transaksi tercatat.</p>;
  }
  return (
    <>
      {rows.map((tx) => (
        <div className="row-item" key={`${tx.id}-${tx.tx_hash}`}>
          <div className="row-main">
            <div className="row-title">
              {directionLabel(tx.direction)}
              <span className="muted"> · {networkLabel(tx.network_id)}</span>
            </div>
            <div className="small-text">{tx.amount}</div>
            <div className="muted small-text">
              Fee: {tx.fee} · {fmtDate(tx.created_at)}
            </div>
            <div className="mono break small-text">{tx.tx_hash}</div>
            {tx.explorer_url ? (
              <a className="explorer-link" href={tx.explorer_url} target="_blank" rel="noreferrer">
                Lihat di explorer <Icon d={ICONS.external} />
              </a>
            ) : null}
          </div>
          <div className="row-side">
            <span className={txStatusClass(tx.status)}>{txStatusLabel(tx.status)}</span>
          </div>
        </div>
      ))}
    </>
  );
}

function Dashboard({
  portfolio,
  portfolioBusy,
  portfolioError,
  onRefreshPortfolio,
  history,
  historyBusy,
  historyError,
  onRefreshHistory,
  onOpenHistory,
  onTapAsset,
}: {
  portfolio: Portfolio | null;
  portfolioBusy: boolean;
  portfolioError: string;
  onRefreshPortfolio: () => void;
  history: HistoryTx[];
  historyBusy: boolean;
  historyError: string;
  onRefreshHistory: () => void;
  onOpenHistory: () => void;
  onTapAsset: (asset: PortfolioAsset) => void;
}) {
  return (
    <>
      <div className="card">
        <h2>Total Portofolio</h2>
        <div className="total-usd">{portfolio ? `${fmtUsd(portfolio.total_usd)}${portfolio.partial ? '*' : ''}` : '—'}</div>
        <div className="status-line">
          <span className={portfolio && !portfolio.stale && !portfolio.partial ? 'dot ok' : 'dot off'} />
          <span>
            {portfolio
              ? portfolio.partial
                ? `Sebagian aset belum terbaca (${portfolio.failed_count ?? ''} gagal), total belum lengkap`
                : portfolio.stale
                  ? 'Data mungkin kedaluwarsa'
                  : 'Data terbaru dari jaringan'
              : portfolioBusy
                ? 'Memuat saldo dari jaringan…'
                : 'Saldo belum termuat'}
          </span>
        </div>
        {portfolio ? (
          <p className="muted small-text">
            Diperbarui: {fmtDate(portfolio.updated_at)}
            {portfolio.prices_updated_at
              ? ` · Harga: ${fmtDate(portfolio.prices_updated_at)}`
              : ' · Harga USD belum tersedia'}
          </p>
        ) : null}
        {portfolioError ? <p className="error">{portfolioError}</p> : null}
        <button type="button" className="btn ghost block" disabled={portfolioBusy}
          onClick={onRefreshPortfolio}>
          <Icon d={ICONS.refresh} />
          {portfolioBusy ? 'Memuat ulang…' : 'Refresh Portofolio'}
        </button>
      </div>

      <Warning>
        Gunakan testnet terlebih dahulu dan jangan simpan aset dalam jumlah besar.
        Aplikasi ini belum diaudit keamanan secara independen.
      </Warning>

      <h2 className="section-head">Aset</h2>
      {portfolio && portfolio.assets.length > 0 ? (
        <div className="asset-list">
          {portfolio.assets.map((a, i) => (
            <AssetRow key={String(a.id)} asset={a} index={i}
              loading={portfolioBusy} onTap={onTapAsset} />
          ))}
        </div>
      ) : (
        <div className="card">
          <p className="muted">
            {portfolioBusy
              ? 'Memuat aset…'
              : 'Belum ada data aset. Tekan Refresh Portofolio untuk membaca saldo on-chain.'}
          </p>
        </div>
      )}
      <p className="muted small-text asset-note">
        Ketuk aset untuk QR terima, alamat, dan tombol Kirim. Saldo “—” berarti
        nilai belum berhasil dibaca, bukan nol.
      </p>

      <div className="card">
        <h2>Riwayat Terakhir</h2>
        {historyError ? <p className="error">{historyError}</p> : null}
        {historyBusy && history.length === 0 ? (
          <p className="muted">Memuat riwayat…</p>
        ) : (
          <HistoryList transactions={history} limit={5} />
        )}
        <div className="btn-row">
          <button type="button" className="btn ghost" disabled={historyBusy}
            onClick={onRefreshHistory}>
            <Icon d={ICONS.refresh} />
            {historyBusy ? 'Memuat ulang…' : 'Refresh Riwayat'}
          </button>
          <button type="button" className="btn ghost" onClick={onOpenHistory}>
            Lihat Semua
          </button>
        </div>
      </div>
    </>
  );
}

function HistoryPage({
  history,
  historyBusy,
  historyError,
  onRefresh,
  onBack,
}: {
  history: HistoryTx[];
  historyBusy: boolean;
  historyError: string;
  onRefresh: () => void;
  onBack: () => void;
}) {
  return (
    <div className="card">
      <h2>Riwayat Transaksi</h2>
      {historyError ? <p className="error">{historyError}</p> : null}
      {historyBusy && history.length === 0 ? (
        <p className="muted">Memuat riwayat…</p>
      ) : (
        <HistoryList transactions={history} />
      )}
      <div className="btn-row">
        <button type="button" className="btn primary" disabled={historyBusy} onClick={onRefresh}>
          <Icon d={ICONS.refresh} />
          {historyBusy ? 'Memuat ulang…' : 'Refresh Riwayat'}
        </button>
        <button type="button" className="btn ghost" onClick={onBack}>
          Kembali
        </button>
      </div>
    </div>
  );
}

function Assets({
  addresses,
  portfolio,
  portfolioBusy,
  portfolioError,
  onRefreshPortfolio,
  onTapAsset,
  onSendToken,
}: {
  addresses: Address[];
  portfolio: Portfolio | null;
  portfolioBusy: boolean;
  portfolioError: string;
  onRefreshPortfolio: () => void;
  onTapAsset: (asset: PortfolioAsset) => void;
  onSendToken: (networkId: string, contract: string, symbol: string) => void;
}) {
  return (
    <>
      <h2 className="section-head">Aset &amp; Saldo</h2>
      {portfolioError ? <p className="error">{portfolioError}</p> : null}
      {portfolio && portfolio.assets.length > 0 ? (
        <div className="asset-list">
          {portfolio.assets.map((a, i) => (
            <AssetRow key={String(a.id)} asset={a} index={i}
              loading={portfolioBusy} onTap={onTapAsset} />
          ))}
        </div>
      ) : (
        <div className="card">
          <>
            <p className="muted">
              {portfolioBusy
                ? 'Memuat saldo on-chain…'
                : 'Data portofolio belum termuat. Alamat terima per jaringan:'}
            </p>
            {!portfolioBusy
              ? addresses.map((a) => (
                  <div className="row-item" key={a.network_id}>
                    <div className="row-main">
                      <div className="row-title">
                        {a.network_name || networkLabel(a.network_id)}
                        <span className="symbol">{a.symbol}</span>
                      </div>
                      <div className="mono break">{a.address}</div>
                    </div>
                    <div className="row-side">
                      <div className="balance">—</div>
                      <CopyButton text={a.address} label={`Salin alamat ${a.network_name}`} />
                    </div>
                  </div>
                ))
              : null}
          </>
        </div>
      )}
      <button type="button" className="btn ghost block" disabled={portfolioBusy}
        onClick={onRefreshPortfolio}>
        <Icon d={ICONS.refresh} />
        {portfolioBusy ? 'Memuat ulang…' : 'Refresh Saldo'}
      </button>
      <p className="muted small-text asset-note">
        Ketuk aset untuk detail, QR terima, dan Kirim. Pastikan jaringan pengirim
        sama dengan jaringan alamat terima sebelum menerima aset.
      </p>
      <CustomTokens onSendToken={onSendToken} onChanged={onRefreshPortfolio} />
    </>
  );
}

function categoryLabel(category: string): string {
  const c = category.toLowerCase();
  if (c.includes('high') || c.includes('danger') || c.includes('scam') || c.includes('risky')) {
    return 'Indikator risiko tinggi';
  }
  if (c.includes('medium') || c.includes('caution') || c.includes('warning') || c.includes('moderate')) {
    return 'Perlu kehati-hatian';
  }
  if (c.includes('low') || c.includes('safe') || c.includes('ok')) {
    return 'Indikator risiko terdeteksi rendah';
  }
  return category;
}

function MetadataView({ metadata }: { metadata: TokenMetadata }) {
  return (
    <div className="inspect-box">
      <KvRow label="Nama">{metadata.name}</KvRow>
      <KvRow label="Simbol">{metadata.symbol}</KvRow>
      <KvRow label="Desimal">{metadata.decimals}</KvRow>
      <KvRow label="Total supply">{metadata.total_supply_display}</KvRow>
    </div>
  );
}

function InspectorView({ result }: { result: InspectResult }) {
  const indicators = Object.entries(result.indicators || {});
  return (
    <div className="inspect-box">
      <KvRow label="Kategori">{categoryLabel(result.category)}</KvRow>
      <KvRow label="Sumber">{result.source}</KvRow>
      <MetadataView metadata={result.metadata} />
      {result.reasons.length > 0 ? (
        <>
          <h4 className="subhead">Alasan</h4>
          <ul className="plain-list">
            {result.reasons.map((r, i) => <li key={i}>{r}</li>)}
          </ul>
        </>
      ) : null}
      {indicators.length > 0 ? (
        <>
          <h4 className="subhead">Indikator</h4>
          {indicators.map(([k, v]) => (
            <KvRow key={k} label={k}>
              {typeof v === 'object' && v !== null ? JSON.stringify(v) : String(v)}
            </KvRow>
          ))}
        </>
      ) : null}
      <p className="warn-text">
        Hasil pemeriksaan ini hanya indikator dari data yang tersedia — bukan
        jaminan token ini aman. Token bisa berubah perilaku, likuiditas bisa
        hilang, dan nama/simbol bisa meniru token terkenal. Selalu verifikasi
        alamat contract dari sumber resmi proyeknya.
      </p>
    </div>
  );
}

function CustomTokens({
  onSendToken,
  onChanged,
}: {
  onSendToken: (networkId: string, contract: string, symbol: string) => void;
  onChanged: () => void;
}) {
  const [tokens, setTokens] = useState<CustomToken[]>([]);
  const [loading, setLoading] = useState(true);
  const [network, setNetwork] = useState('ethereum');
  const [contract, setContract] = useState('');
  const [validation, setValidation] = useState<
    { valid: boolean; checksummed?: string; error?: string } | null
  >(null);
  const [addedMetadata, setAddedMetadata] = useState<TokenMetadata | null>(null);
  const [inspect, setInspect] = useState<{ key: string; result: InspectResult } | null>(null);
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');
  const [msg, setMsg] = useState('');

  const refresh = useCallback(async () => {
    try {
      const res = await bridge.listCustomTokens();
      setTokens(res.tokens);
    } catch (e) {
      setError(errText(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const validate = async () => {
    setBusy('validate'); setError(''); setMsg(''); setValidation(null);
    try {
      setValidation(await bridge.validateContractAddress(network, contract.trim()));
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const save = async () => {
    setBusy('save'); setError(''); setMsg(''); setAddedMetadata(null);
    try {
      const res = await bridge.addCustomToken(network, contract.trim());
      setAddedMetadata(res.metadata);
      setContract('');
      setValidation(null);
      setMsg(`Token ${res.metadata.symbol} tersimpan dengan metadata on-chain di bawah.`);
      await refresh();
      onChanged();
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const runInspect = async (key: string, networkId: string, contractAddress: string) => {
    setBusy(`inspect-${key}`); setError('');
    try {
      const result = await bridge.inspectToken(networkId, contractAddress);
      setInspect({ key, result });
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const toggleFavorite = async (t: CustomToken) => {
    setBusy(`fav-${t.id}`); setError('');
    try {
      const res = await bridge.toggleFavoriteToken(t.id);
      setTokens((prev) => prev.map((x) => (x.id === t.id ? res.token : x)));
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const remove = async (t: CustomToken) => {
    setBusy(`del-${t.id}`); setError('');
    try {
      await bridge.removeCustomToken(t.id);
      setTokens((prev) => prev.filter((x) => x.id !== t.id));
      onChanged();
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  return (
    <div className="card">
      <h2>Token Kustom (EVM)</h2>
      <p className="muted">
        Tambahkan contract token di Ethereum, BNB Smart Chain, atau Polygon.
        Metadata dibaca langsung dari contract on-chain; bila alamat bukan token,
        penambahan akan gagal dengan pesan apa adanya. Nama dan simbol token bisa
        meniru token terkenal — selalu cocokkan alamat contract-nya.
      </p>
      <label className="field">
        <span>Jaringan</span>
        <select value={network}
          onChange={(e) => { setNetwork(e.target.value); setValidation(null); setInspect(null); }}>
          {EVM_NETWORKS.map((n) => (
            <option key={n.id} value={n.id}>{n.label}</option>
          ))}
        </select>
      </label>
      <label className="field">
        <span>Alamat contract</span>
        <input type="text" autoCapitalize="none" autoCorrect="off" spellCheck={false}
          value={contract}
          onChange={(e) => { setContract(e.target.value); setValidation(null); }}
          placeholder="0x…" />
      </label>
      {validation?.valid ? (
        <p className="ok-text">
          Alamat contract valid{validation.checksummed ? `: ${validation.checksummed}` : ''}.
        </p>
      ) : null}
      {validation && !validation.valid ? (
        <p className="error">{validation.error || 'Alamat contract tidak valid.'}</p>
      ) : null}
      {error ? <p className="error">{error}</p> : null}
      {msg ? <p className="ok-text">{msg}</p> : null}
      {addedMetadata ? <MetadataView metadata={addedMetadata} /> : null}
      <div className="btn-row">
        <button type="button" className="btn ghost" disabled={!!busy || !contract.trim()}
          onClick={() => void validate()}>
          {busy === 'validate' ? 'Memvalidasi…' : 'Validasi'}
        </button>
        <button type="button" className="btn ghost" disabled={!!busy || !contract.trim()}
          onClick={() => void runInspect('form', network, contract.trim())}>
          {busy === 'inspect-form' ? 'Memeriksa…' : 'Inspector'}
        </button>
        <button type="button" className="btn primary" disabled={!!busy || !contract.trim()}
          onClick={() => void save()}>
          {busy === 'save' ? 'Membaca metadata…' : 'Tambah Token'}
        </button>
      </div>
      {inspect?.key === 'form' ? <InspectorView result={inspect.result} /> : null}

      <h3 className="subhead">Token Tersimpan</h3>
      {loading ? (
        <p className="muted">Memuat token kustom…</p>
      ) : tokens.length === 0 ? (
        <p className="muted">Belum ada token kustom tersimpan.</p>
      ) : (
        tokens.map((t) => (
          <div key={t.id}>
            <div className="row-item">
              <div className="row-main">
                <div className="row-title">
                  {t.symbol || 'Token tanpa simbol'}
                  <span className="muted"> · {networkLabel(t.network)}</span>
                </div>
                <div className="mono break">{t.contract_address}</div>
                <div className="muted small-text">
                  Status metadata: {t.metadata_status} ·{' '}
                  {t.verified ? 'Terverifikasi' : 'Belum terverifikasi'}
                  {t.decimals !== null ? ` · Desimal: ${t.decimals}` : ''}
                </div>
                <div className="btn-row">
                  <button type="button" className="btn small ghost" disabled={!!busy}
                    onClick={() => void runInspect(String(t.id), t.network, t.contract_address)}>
                    {busy === `inspect-${t.id}` ? 'Memeriksa…' : 'Inspector'}
                  </button>
                  <button type="button" className="btn small ghost"
                    onClick={() => onSendToken(t.network, t.contract_address, t.symbol || 'Token')}>
                    <Icon d={ICONS.send} /> Kirim
                  </button>
                </div>
              </div>
              <div className="row-side">
                <button type="button"
                  className={t.favorite ? 'icon-btn active' : 'icon-btn'}
                  aria-label={t.favorite ? 'Hapus dari favorit' : 'Tandai favorit'}
                  aria-pressed={t.favorite}
                  disabled={!!busy}
                  onClick={() => void toggleFavorite(t)}>
                  <Icon d={ICONS.star} />
                </button>
                <button type="button" className="icon-btn danger"
                  aria-label="Hapus token kustom" disabled={!!busy}
                  onClick={() => void remove(t)}>
                  <Icon d={ICONS.trash} />
                </button>
              </div>
            </div>
            {inspect?.key === String(t.id) ? <InspectorView result={inspect.result} /> : null}
          </div>
        ))
      )}
    </div>
  );
}

interface SendAssetOption {
  key: string;
  network_id: string;
  network_name: string;
  symbol: string;
  contract_address: string | null;
  balance_display: string | null;
}

function SendPage({
  portfolio,
  prefill,
  onExecuted,
}: {
  portfolio: Portfolio | null;
  prefill: SendPrefill | null;
  onExecuted: () => void;
}) {
  const options: SendAssetOption[] = (portfolio?.assets ?? []).map((a) => ({
    key: String(a.id),
    network_id: a.network_id,
    network_name: a.network_name || networkLabel(a.network_id),
    symbol: a.symbol,
    contract_address: a.contract_address,
    balance_display: a.balance_display,
  }));

  // Prefill dari detail aset / token kustom / draft AI yang belum ada di portofolio.
  const prefillMatch = prefill
    ? options.find(
        (o) =>
          o.network_id === prefill.network_id &&
          (prefill.contract_address
            ? o.contract_address?.toLowerCase() === prefill.contract_address.toLowerCase()
            : prefill.symbol
              ? o.symbol.toLowerCase() === prefill.symbol.toLowerCase()
              : o.contract_address === null),
      )
    : undefined;
  const synthetic: SendAssetOption | null =
    prefill && !prefillMatch
      ? {
          key: 'prefill',
          network_id: prefill.network_id,
          network_name: networkLabel(prefill.network_id),
          symbol: prefill.symbol || 'Aset',
          contract_address: prefill.contract_address,
          balance_display: null,
        }
      : null;
  const allOptions = synthetic ? [synthetic, ...options] : options;

  const [selectedKey, setSelectedKey] = useState<string>(
    prefillMatch?.key ?? synthetic?.key ?? '',
  );
  const [to, setTo] = useState(prefill?.to ?? '');
  const [amount, setAmount] = useState(prefill?.amount ?? '');
  const [preview, setPreview] = useState<SendPreview | null>(null);
  const [password, setPassword] = useState('');
  const [confirmed, setConfirmed] = useState(false);
  const [result, setResult] = useState<SendResult | null>(null);
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');

  useEffect(() => {
    // Portofolio bisa termuat setelah halaman dibuka; pastikan pilihan valid.
    if (allOptions.length > 0 && !allOptions.some((o) => o.key === selectedKey)) {
      setSelectedKey(prefillMatch?.key ?? allOptions[0].key);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [portfolio]);

  const selected = allOptions.find((o) => o.key === selectedKey) ?? null;
  const amountValid = /^\d+(\.\d+)?$/.test(amount.trim()) && Number(amount) > 0;

  const invalidate = () => {
    setPreview(null);
    setConfirmed(false);
    setResult(null);
  };

  const runPreview = async () => {
    if (!selected) return;
    setBusy('preview'); setError(''); setResult(null);
    try {
      const res = await bridge.sendPreview({
        network_id: selected.network_id,
        contract_address: selected.contract_address,
        to: to.trim(),
        amount: amount.trim(),
      });
      setPreview(res);
      setConfirmed(false);
    } catch (e) {
      setPreview(null);
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const execute = async () => {
    if (!selected || !preview) return;
    setBusy('execute'); setError('');
    try {
      const res = await bridge.sendExecute({
        network_id: selected.network_id,
        contract_address: selected.contract_address,
        to: to.trim(),
        amount: amount.trim(),
        password,
      });
      setResult(res);
      setPassword('');
      setConfirmed(false);
      onExecuted();
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  return (
    <div className="card">
      <h2>Kirim Aset</h2>
      {prefill?.note ? (
        <div className="inspect-box">
          <p className="warn-text">
            Formulir ini diisi dari draft AI Assistant. Periksa jaringan, alamat
            tujuan, dan jumlah dengan teliti — AI tidak bisa mengirim apa pun,
            hanya kamu yang bisa menandatangani.
          </p>
          <p className="muted small-text">Catatan draft: {prefill.note}</p>
        </div>
      ) : null}

      {allOptions.length === 0 ? (
        <p className="muted">
          Daftar aset belum termuat dari portofolio. Buka Beranda dan tekan Refresh
          Portofolio terlebih dahulu, lalu kembali ke sini.
        </p>
      ) : (
        <>
          <label className="field">
            <span>Jaringan &amp; aset</span>
            <select
              value={selectedKey}
              onChange={(e) => { setSelectedKey(e.target.value); invalidate(); }}
            >
              {allOptions.map((o) => (
                <option key={o.key} value={o.key}>
                  {o.symbol} — {o.network_name}
                  {o.balance_display ? ` (saldo ${o.balance_display})` : ''}
                </option>
              ))}
            </select>
          </label>
          {selected ? (
            <p className="muted small-text">
              Saldo: {selected.balance_display ?? '—'} {selected.symbol} di{' '}
              {selected.network_name}.
              {selected.contract_address
                ? ` Contract: ${selected.contract_address}`
                : ' Aset native jaringan ini.'}
            </p>
          ) : null}
          <label className="field">
            <span>Alamat tujuan</span>
            <input type="text" autoCapitalize="none" autoCorrect="off" spellCheck={false}
              value={to}
              onChange={(e) => { setTo(e.target.value); invalidate(); }}
              placeholder="Alamat penerima di jaringan yang sama" />
          </label>
          <label className="field">
            <span>Jumlah{selected ? ` (${selected.symbol})` : ''}</span>
            <input type="text" inputMode="decimal" autoCapitalize="none" autoCorrect="off"
              spellCheck={false} value={amount}
              onChange={(e) => { setAmount(e.target.value); invalidate(); }}
              placeholder="0.0" />
          </label>
          {amount && !amountValid ? (
            <p className="error">Jumlah harus angka lebih dari 0, gunakan titik untuk desimal.</p>
          ) : null}
          <Warning>
            Transaksi blockchain tidak bisa dibatalkan. Pastikan alamat tujuan dan
            jaringannya benar — mengirim ke jaringan yang salah dapat menghilangkan
            aset secara permanen.
          </Warning>
          {error ? <p className="error">{error}</p> : null}
          <button type="button" className="btn primary block"
            disabled={!!busy || !selected || !to.trim() || !amountValid}
            onClick={() => void runPreview()}>
            {busy === 'preview' ? 'Membuat pratinjau…' : 'Pratinjau Transaksi'}
          </button>
        </>
      )}

      {preview ? (
        <div className="inspect-box">
          <h3 className="subhead">Pratinjau — Periksa Sebelum Kirim</h3>
          <KvRow label="Jaringan">{preview.network_name}</KvRow>
          <KvRow label="Dari"><span className="mono break">{preview.from}</span></KvRow>
          <KvRow label="Ke"><span className="mono break">{preview.to}</span></KvRow>
          <KvRow label="Jumlah">{preview.amount_display} {preview.symbol}</KvRow>
          <KvRow label="Biaya jaringan (fee)">{preview.fee_display}</KvRow>
          <KvRow label="Total">{preview.total_display}</KvRow>
          {preview.warnings.map((w, i) => (
            <p className="warn-text" key={i}>{w}</p>
          ))}
          <label className="check-row">
            <input type="checkbox" checked={confirmed}
              onChange={(e) => setConfirmed(e.target.checked)} />
            <span>
              Saya sudah memeriksa jaringan, alamat tujuan, jumlah, dan fee di atas
              dan memahami transaksi ini tidak bisa dibatalkan.
            </span>
          </label>
          <label className="field">
            <span>Kata sandi vault untuk menandatangani</span>
            <input type="password" autoComplete="current-password" value={password}
              onChange={(e) => setPassword(e.target.value)} />
          </label>
          <button type="button" className="btn primary block big"
            disabled={!!busy || !confirmed || !password}
            onClick={() => void execute()}>
            {busy === 'execute' ? 'Mengirim…' : `Kirim ${preview.amount_display} ${preview.symbol}`}
          </button>
        </div>
      ) : null}

      {result ? (
        <div className="inspect-box">
          <h3 className="subhead ok-text">Transaksi Terkirim</h3>
          <KvRow label="Status">{txStatusLabel(result.status)}</KvRow>
          <KvRow label="Tx hash"><span className="mono break">{result.tx_hash}</span></KvRow>
          <div className="btn-row">
            <CopyButton text={result.tx_hash} label="Salin tx hash" />
            {result.explorer_url ? (
              <a className="btn small ghost" href={result.explorer_url} target="_blank" rel="noreferrer">
                Lihat di explorer <Icon d={ICONS.external} />
              </a>
            ) : null}
          </div>
          <p className="muted small-text">
            Status akhir mengikuti konfirmasi jaringan; pantau di Riwayat.
          </p>
        </div>
      ) : null}
    </div>
  );
}

interface SwapTokenOption {
  value: string; // 'native' | contract | 'custom'
  label: string;
}

function SwapPage({ onExecuted }: { onExecuted: () => void }) {
  const [network, setNetwork] = useState('ethereum');
  const [customTokens, setCustomTokens] = useState<CustomToken[]>([]);
  const [tokenInSel, setTokenInSel] = useState('native');
  const [tokenOutSel, setTokenOutSel] = useState(USDT_CONTRACT.ethereum);
  const [tokenInCustom, setTokenInCustom] = useState('');
  const [tokenOutCustom, setTokenOutCustom] = useState('');
  const [amount, setAmount] = useState('');
  const [slippageBps, setSlippageBps] = useState(50);
  const [quote, setQuote] = useState<SwapQuote | null>(null);
  const [password, setPassword] = useState('');
  const [confirmed, setConfirmed] = useState(false);
  const [result, setResult] = useState<SwapResult | null>(null);
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');

  useEffect(() => {
    bridge.listCustomTokens()
      .then((res) => setCustomTokens(res.tokens))
      .catch(() => setCustomTokens([]));
  }, []);

  const net = EVM_NETWORKS.find((n) => n.id === network) ?? EVM_NETWORKS[0];
  const options: SwapTokenOption[] = [
    { value: 'native', label: `${net.nativeSymbol} (native)` },
    { value: USDT_CONTRACT[network], label: `USDT (${net.label})` },
    ...customTokens
      .filter(
        (t) =>
          t.network === network &&
          t.contract_address.toLowerCase() !== USDT_CONTRACT[network].toLowerCase(),
      )
      .map((t) => ({
        value: t.contract_address,
        label: `${t.symbol || 'Token kustom'} (${t.contract_address.slice(0, 6)}…${t.contract_address.slice(-4)})`,
      })),
    { value: 'custom', label: 'Contract lain…' },
  ];

  const tokenIn = tokenInSel === 'custom' ? tokenInCustom.trim() : tokenInSel;
  const tokenOut = tokenOutSel === 'custom' ? tokenOutCustom.trim() : tokenOutSel;
  const amountValid = /^\d+(\.\d+)?$/.test(amount.trim()) && Number(amount) > 0;
  const sameToken =
    tokenIn !== '' && tokenOut !== '' && tokenIn.toLowerCase() === tokenOut.toLowerCase();

  const invalidate = () => {
    setQuote(null);
    setConfirmed(false);
    setResult(null);
  };

  const changeNetwork = (id: string) => {
    setNetwork(id);
    setTokenInSel('native');
    setTokenOutSel(USDT_CONTRACT[id]);
    setTokenInCustom('');
    setTokenOutCustom('');
    invalidate();
  };

  const runQuote = async () => {
    setBusy('quote'); setError(''); setResult(null);
    try {
      const res = await bridge.swapQuote({
        network_id: network,
        token_in: tokenIn,
        token_out: tokenOut,
        amount: amount.trim(),
        slippage_bps: slippageBps,
      });
      setQuote(res);
      setConfirmed(false);
    } catch (e) {
      setQuote(null);
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const execute = async () => {
    setBusy('execute'); setError('');
    try {
      const res = await bridge.swapExecute({
        network_id: network,
        token_in: tokenIn,
        token_out: tokenOut,
        amount: amount.trim(),
        slippage_bps: slippageBps,
        password,
      });
      setResult(res);
      setPassword('');
      setConfirmed(false);
      onExecuted();
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const tokenField = (
    label: string,
    sel: string,
    setSel: (v: string) => void,
    custom: string,
    setCustom: (v: string) => void,
  ) => (
    <>
      <label className="field">
        <span>{label}</span>
        <select value={sel} onChange={(e) => { setSel(e.target.value); invalidate(); }}>
          {options.map((o) => (
            <option key={o.value} value={o.value}>{o.label}</option>
          ))}
        </select>
      </label>
      {sel === 'custom' ? (
        <label className="field">
          <span>Alamat contract {label.toLowerCase()}</span>
          <input type="text" autoCapitalize="none" autoCorrect="off" spellCheck={false}
            value={custom}
            onChange={(e) => { setCustom(e.target.value); invalidate(); }}
            placeholder="0x…" />
        </label>
      ) : null}
    </>
  );

  return (
    <div className="card">
      <h2>Swap via DEX</h2>
      <p className="muted">
        Quote diambil langsung dari DEX di jaringan terpilih. Harga bisa berubah
        sebelum transaksi terkonfirmasi; slippage membatasi selisih terburuk yang
        kamu terima. Setiap swap tetap memerlukan konfirmasi dan kata sandimu.
      </p>
      <label className="field">
        <span>Jaringan</span>
        <select value={network} onChange={(e) => changeNetwork(e.target.value)}>
          {EVM_NETWORKS.map((n) => (
            <option key={n.id} value={n.id}>{n.label}</option>
          ))}
        </select>
      </label>
      {tokenField('Token dijual (dari)', tokenInSel, setTokenInSel, tokenInCustom, setTokenInCustom)}
      {tokenField('Token dibeli (ke)', tokenOutSel, setTokenOutSel, tokenOutCustom, setTokenOutCustom)}
      {sameToken ? <p className="error">Token asal dan tujuan tidak boleh sama.</p> : null}
      <label className="field">
        <span>Jumlah dijual</span>
        <input type="text" inputMode="decimal" autoCapitalize="none" autoCorrect="off"
          spellCheck={false} value={amount}
          onChange={(e) => { setAmount(e.target.value); invalidate(); }}
          placeholder="0.0" />
      </label>
      {amount && !amountValid ? (
        <p className="error">Jumlah harus angka lebih dari 0, gunakan titik untuk desimal.</p>
      ) : null}
      <span className="field-label">Toleransi slippage</span>
      <div className="segmented" role="group" aria-label="Toleransi slippage">
        {SLIPPAGE_OPTIONS.map((o) => (
          <button key={o.bps} type="button"
            className={slippageBps === o.bps ? 'seg active' : 'seg'}
            aria-pressed={slippageBps === o.bps}
            onClick={() => { setSlippageBps(o.bps); invalidate(); }}>
            {o.label}
          </button>
        ))}
      </div>
      {error ? <p className="error">{error}</p> : null}
      <button type="button" className="btn primary block"
        disabled={!!busy || !amountValid || sameToken || !tokenIn || !tokenOut}
        onClick={() => void runQuote()}>
        {busy === 'quote' ? 'Mengambil quote…' : 'Minta Quote'}
      </button>

      {quote ? (
        <div className="inspect-box">
          <h3 className="subhead">Quote {quote.dex}</h3>
          <KvRow label="Pasangan">{quote.symbol_in} ke {quote.symbol_out}</KvRow>
          <KvRow label="Estimasi diterima">
            {quote.amount_out_display} {quote.symbol_out}
          </KvRow>
          <KvRow label="Minimum diterima (setelah slippage)">
            {quote.min_received_display} {quote.symbol_out}
          </KvRow>
          <KvRow label="Price impact">
            {quote.price_impact_percent === null
              ? '— (tidak tersedia dari DEX)'
              : `${quote.price_impact_percent}%`}
          </KvRow>
          <KvRow label="Router"><span className="mono break">{quote.router}</span></KvRow>
          {quote.path.length > 0 ? (
            <KvRow label="Rute">
              <span className="mono break">{quote.path.join(' → ')}</span>
            </KvRow>
          ) : null}
          {quote.needs_approval ? (
            <p className="warn-text">
              Token yang dijual memerlukan approval terlebih dahulu: akan ada
              transaksi approve terpisah ke router DEX sebelum swap, masing-masing
              dengan fee jaringan sendiri. Approval memberi router izin memindahkan
              token sejumlah yang disetujui — periksa kembali sebelum melanjutkan.
            </p>
          ) : (
            <p className="muted small-text">Tidak perlu approval token tambahan.</p>
          )}
          {quote.warnings.map((w, i) => (
            <p className="warn-text" key={i}>{w}</p>
          ))}
          <label className="check-row">
            <input type="checkbox" checked={confirmed}
              onChange={(e) => setConfirmed(e.target.checked)} />
            <span>
              Saya memahami estimasi di atas bisa berubah, menerima minimum diterima
              setelah slippage, dan transaksi tidak bisa dibatalkan setelah terkirim.
            </span>
          </label>
          <label className="field">
            <span>Kata sandi vault untuk menandatangani</span>
            <input type="password" autoComplete="current-password" value={password}
              onChange={(e) => setPassword(e.target.value)} />
          </label>
          <button type="button" className="btn primary block big"
            disabled={!!busy || !confirmed || !password}
            onClick={() => void execute()}>
            {busy === 'execute' ? 'Menjalankan swap…' : `Swap ke ${quote.symbol_out}`}
          </button>
        </div>
      ) : null}

      {result ? (
        <div className="inspect-box">
          <h3 className="subhead ok-text">Swap Terkirim</h3>
          <KvRow label="Status">{txStatusLabel(result.status)}</KvRow>
          <KvRow label="Tx hash swap">
            <span className="mono break">{result.tx_hash}</span>
          </KvRow>
          {result.approval_tx_hash ? (
            <KvRow label="Tx hash approval">
              <span className="mono break">{result.approval_tx_hash}</span>
            </KvRow>
          ) : null}
          <div className="btn-row">
            <CopyButton text={result.tx_hash} label="Salin tx hash swap" />
            {result.explorer_url ? (
              <a className="btn small ghost" href={result.explorer_url} target="_blank" rel="noreferrer">
                Lihat di explorer <Icon d={ICONS.external} />
              </a>
            ) : null}
          </div>
          <p className="muted small-text">
            Hasil akhir mengikuti konfirmasi jaringan; pantau di Riwayat.
          </p>
        </div>
      ) : null}
    </div>
  );
}

function AiAssistant({
  relayUrl,
  onRelaySaved,
  onReviewDraft,
}: {
  relayUrl: string;
  onRelaySaved: (url: string) => void;
  onReviewDraft: (draft: AiDraft) => void;
}) {
  const [relay, setRelay] = useState<RelayStatus>({ connected: false, lastError: '' });
  const [tokens, setTokens] = useState<McpToken[]>([]);
  const [drafts, setDrafts] = useState<AiDraft[]>([]);
  const [log, setLog] = useState<McpLogEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [label, setLabel] = useState('');
  const [newToken, setNewToken] = useState('');
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');
  const [msg, setMsg] = useState('');

  const refreshTokens = useCallback(async () => {
    const res = await bridge.listMcpTokens();
    setTokens(res.tokens);
  }, []);

  const refreshDraftsAndLog = useCallback(async () => {
    const [d, s] = await Promise.all([bridge.listDrafts(), bridge.mcpStatus()]);
    setDrafts(d.drafts);
    setLog(s.request_log);
  }, []);

  useEffect(() => {
    let alive = true;
    (async () => {
      try {
        await Promise.all([refreshTokens(), refreshDraftsAndLog()]);
      } catch (e) {
        if (alive) setError(errText(e));
      } finally {
        if (alive) setLoading(false);
      }
    })();
    return () => { alive = false; };
  }, [refreshDraftsAndLog, refreshTokens]);

  // Poll status relay nyata dari plugin Kotlin.
  useEffect(() => {
    let alive = true;
    const poll = () => {
      bridge.relayStatus()
        .then((s) => { if (alive) setRelay(s); })
        .catch((e) => {
          if (alive) setRelay({ connected: false, lastError: errText(e) });
        });
    };
    poll();
    const timer = window.setInterval(poll, 3000);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, []);

  // Setelah token dibuat/dicabut, registrasi hash di relay harus diperbarui:
  // panggil relayStart lagi bila sedang terhubung.
  const reregisterIfConnected = async (): Promise<string> => {
    const current = await bridge.relayStatus().catch(() => relay);
    if (!current.connected) return '';
    try {
      await bridge.relayStart(relayUrl);
      setRelay(await bridge.relayStatus());
      return ' Registrasi token di relay diperbarui.';
    } catch (e) {
      return ` Namun pembaruan registrasi di relay gagal: ${errText(e)} Putuskan lalu hubungkan ulang relay.`;
    }
  };

  const connect = async () => {
    setBusy('connect'); setError(''); setMsg('');
    try {
      await bridge.relayStart(relayUrl);
      setRelay(await bridge.relayStatus());
      setMsg('Relay MCP dihubungkan. AI Assistant kini bisa membaca data read-only dengan token yang valid.');
    } catch (e) {
      setError(errText(e));
      setRelay(await bridge.relayStatus().catch(() => relay));
    } finally {
      setBusy('');
    }
  };

  const disconnect = async () => {
    setBusy('disconnect'); setError(''); setMsg('');
    try {
      await bridge.relayStop();
      setRelay(await bridge.relayStatus());
      setMsg('Relay MCP diputuskan. AI Assistant tidak bisa mengakses wallet sampai dihubungkan lagi.');
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const generate = async () => {
    setBusy('generate'); setError(''); setMsg('');
    try {
      const res = await bridge.generateMcpToken(label.trim() || 'MCP Token');
      setNewToken(res.token);
      setLabel('');
      await refreshTokens();
      setMsg((await reregisterIfConnected()).trim());
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const revoke = async (t: McpToken) => {
    setBusy(`revoke-${t.id}`); setError(''); setMsg('');
    try {
      await bridge.revokeMcpToken(t.id);
      await refreshTokens();
      setMsg(`Token "${t.label}" dicabut.${await reregisterIfConnected()}`);
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const dismiss = async (draft: AiDraft) => {
    setBusy(`dismiss-${draft.id}`); setError('');
    try {
      await bridge.dismissDraft(draft.id);
      setDrafts((prev) => prev.filter((d) => d.id !== draft.id));
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const refreshAll = async () => {
    setBusy('refresh'); setError('');
    try {
      await Promise.all([refreshTokens(), refreshDraftsAndLog()]);
      setRelay(await bridge.relayStatus());
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  return (
    <>
      <div className="card">
        <h2>Status Relay MCP</h2>
        <div className="status-line">
          <span className={relay.connected ? 'dot ok' : 'dot off'} />
          <span>
            {relay.connected
              ? 'Terhubung ke relay — AI Assistant aktif (read-only)'
              : 'Tidak terhubung — AI Assistant tidak bisa mengakses wallet'}
          </span>
        </div>
        {relay.lastError ? <p className="error">{relay.lastError}</p> : null}
        <p className="muted small-text">
          Relay hanya meneruskan permintaan MCP read-only. Kunci privat, frasa
          pemulihan, dan kata sandi tidak pernah meninggalkan perangkat, dan AI
          tidak bisa menandatangani atau mengirim transaksi.
        </p>
        <RelayUrlForm
          key={relayUrl}
          relayUrl={relayUrl}
          onSaved={async (url) => {
            onRelaySaved(url);
            if (relay.connected) {
              await bridge.relayStart(url);
              setRelay(await bridge.relayStatus());
            }
          }}
        />
        {error ? <p className="error">{error}</p> : null}
        {msg ? <p className="ok-text">{msg}</p> : null}
        <div className="btn-row">
          {relay.connected ? (
            <button type="button" className="btn danger" disabled={!!busy}
              onClick={() => void disconnect()}>
              {busy === 'disconnect' ? 'Memutuskan…' : 'Putuskan Relay'}
            </button>
          ) : (
            <button type="button" className="btn primary" disabled={!!busy || !relayUrl.trim()}
              onClick={() => void connect()}>
              {busy === 'connect' ? 'Menghubungkan…' : 'Hubungkan Relay'}
            </button>
          )}
          <button type="button" className="btn ghost" disabled={!!busy}
            onClick={() => void refreshAll()}>
            <Icon d={ICONS.refresh} />
            {busy === 'refresh' ? 'Memuat ulang…' : 'Refresh'}
          </button>
        </div>
        {!relayUrl.trim() ? (
          <p className="muted small-text">Isi dan simpan URL relay terlebih dahulu.</p>
        ) : null}
      </div>

      <div className="card">
        <h2>Draft Transaksi dari AI</h2>
        <p className="muted small-text">
          Draft hanya usulan. Meninjau draft membuka formulir Kirim terisi —
          transaksi baru berjalan bila kamu memeriksa pratinjau dan
          menandatanganinya sendiri dengan kata sandi.
        </p>
        {loading ? (
          <p className="muted">Memuat draft…</p>
        ) : drafts.length === 0 ? (
          <p className="muted">Belum ada draft dari AI Assistant.</p>
        ) : (
          drafts.map((d) => (
            <div className="row-item" key={String(d.id)}>
              <div className="row-main">
                <div className="row-title">
                  {d.amount} {d.symbol}
                  <span className="muted"> · {networkLabel(d.network_id)}</span>
                </div>
                <div className="mono break small-text">Ke: {d.to}</div>
                {d.note ? <div className="muted small-text">{d.note}</div> : null}
                <div className="muted small-text">{fmtDate(d.created_at)}</div>
                <div className="btn-row">
                  <button type="button" className="btn small primary"
                    onClick={() => onReviewDraft(d)}>
                    Tinjau di Formulir Kirim
                  </button>
                  <button type="button" className="btn small ghost" disabled={!!busy}
                    onClick={() => void dismiss(d)}>
                    {busy === `dismiss-${d.id}` ? 'Mengabaikan…' : 'Abaikan'}
                  </button>
                </div>
              </div>
            </div>
          ))
        )}
      </div>

      <div className="card">
        <h2>Token MCP</h2>
        <label className="field">
          <span>Label token</span>
          <input type="text" value={label} onChange={(e) => setLabel(e.target.value)}
            placeholder="mis. Muse AI Assistant" />
        </label>
        <button type="button" className="btn primary block" disabled={busy === 'generate'}
          onClick={() => void generate()}>
          {busy === 'generate' ? 'Membuat token…' : 'Buat Token MCP'}
        </button>

        {newToken ? (
          <div className="token-box">
            <p className="warn-text">
              Token ditampilkan sekali. Salin dan simpan di tempat aman sekarang —
              setelah ditutup, token tidak bisa ditampilkan lagi. Siapa pun yang
              memegang token ini dapat memakai izin read-only-nya selama relay
              terhubung.
            </p>
            <div className="mono break token-value">{newToken}</div>
            <div className="btn-row">
              <CopyButton text={newToken} label="Salin token MCP" />
              <button type="button" className="btn small ghost"
                onClick={() => setNewToken('')}>
                Sudah Disimpan, Sembunyikan
              </button>
            </div>
          </div>
        ) : null}

        <h3 className="subhead">Token Terdaftar</h3>
        {loading ? (
          <p className="muted">Memuat daftar token…</p>
        ) : tokens.length === 0 ? (
          <p className="muted">Belum ada token MCP.</p>
        ) : (
          tokens.map((t) => (
            <div className="row-item" key={t.id}>
              <div className="row-main">
                <div className="row-title">
                  {t.label} <span className="muted">#{t.id}</span>
                </div>
                <div className="muted small-text">
                  Scope: {t.scopes.length ? t.scopes.join(', ') : '—'}
                </div>
                <div className="muted small-text">
                  Dibuat: {fmtDate(t.created_at)} · Status: {t.revoked ? 'dicabut' : 'aktif'}
                </div>
              </div>
              {!t.revoked ? (
                <button type="button" className="btn small danger-ghost"
                  disabled={!!busy} onClick={() => void revoke(t)}>
                  {busy === `revoke-${t.id}` ? 'Mencabut…' : 'Cabut'}
                </button>
              ) : null}
            </div>
          ))
        )}
      </div>

      <div className="card">
        <h2>Log Permintaan MCP</h2>
        {loading ? (
          <p className="muted">Memuat log…</p>
        ) : log.length === 0 ? (
          <p className="muted">Belum ada permintaan MCP tercatat di perangkat ini.</p>
        ) : (
          log.map((entry, i) => (
            <div className="row-item" key={`${entry.ts}-${i}`}>
              <div className="row-main">
                <div className="row-title mono">{entry.tool}</div>
                <div className="muted small-text">{fmtDate(entry.ts)}</div>
              </div>
              <span className={txStatusClass(entry.status)}>{entry.status}</span>
            </div>
          ))
        )}
      </div>

      <div className="card">
        <h2>Izin AI Assistant</h2>
        <h3 className="subhead ok-text">Diizinkan (read-only)</h3>
        <ul className="plain-list">
          <li>Melihat alamat publik per jaringan</li>
          <li>Melihat daftar aset, token kustom, saldo, dan riwayat</li>
          <li>Menganalisis token dan menjelaskan transaksi</li>
          <li>Membuat draft transaksi untuk kamu tinjau manual</li>
        </ul>
        <h3 className="subhead danger-text">Dilarang keras</h3>
        <ul className="plain-list">
          <li>Menandatangani transaksi (signing)</li>
          <li>Mengirim aset, menjalankan swap, atau menyetujui (approve) token</li>
          <li>Mengakses kunci privat, frasa pemulihan, atau kata sandi</li>
          <li>Mengubah pengaturan keamanan wallet</li>
        </ul>
        <p className="muted small-text">
          Setiap transaksi selalu memerlukan konfirmasi manual darimu di aplikasi.
          AI tidak pernah memegang kunci privat.
        </p>
      </div>
    </>
  );
}

function Settings({
  settings,
  relayUrl,
  autoLockMinutes,
  onSettingsChange,
  onTestnetsChanged,
  onLock,
}: {
  settings: WalletSettings | null;
  relayUrl: string;
  autoLockMinutes: number;
  onSettingsChange: (patch: Partial<WalletSettings>) => void;
  onTestnetsChanged: () => Promise<void>;
  onLock: () => void;
}) {
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');
  const [msg, setMsg] = useState('');
  const [rpcDrafts, setRpcDrafts] = useState<Record<string, string>>(
    () => ({ ...(settings?.rpc_urls ?? {}) }),
  );
  const [biometric, setBiometric] = useState<BiometricStatus | null>(null);
  const [bioPassword, setBioPassword] = useState('');

  useEffect(() => {
    setRpcDrafts({ ...(settings?.rpc_urls ?? {}) });
    // Hanya sinkron saat daftar jaringan berubah (mis. testnet di-toggle).
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [Object.keys(settings?.rpc_urls ?? {}).join(',')]);

  useEffect(() => {
    let alive = true;
    bridge.biometricStatus()
      .then((s) => { if (alive) setBiometric(s); })
      .catch(() => { if (alive) setBiometric({ available: false, enabled: false }); });
    return () => { alive = false; };
  }, []);

  const saveAutoLock = async (minutes: number) => {
    setBusy('autolock'); setError(''); setMsg('');
    try {
      await bridge.setAutoLock(minutes);
      onSettingsChange({ auto_lock_minutes: minutes });
      setMsg(
        minutes === 0
          ? 'Auto-lock nonaktif. Wallet tidak akan terkunci otomatis.'
          : `Auto-lock aktif: wallet terkunci setelah ${minutes} menit tanpa aktivitas.`,
      );
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const saveRpc = async (networkId: string) => {
    const url = (rpcDrafts[networkId] ?? '').trim();
    setBusy(`rpc-${networkId}`); setError(''); setMsg('');
    try {
      await bridge.setRpcUrl(networkId, url);
      onSettingsChange({
        rpc_urls: { ...(settings?.rpc_urls ?? {}), [networkId]: url },
      });
      setMsg(`RPC ${networkLabel(networkId)} tersimpan. Refresh portofolio untuk memakai endpoint baru.`);
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const toggleTestnets = async (enabled: boolean) => {
    setBusy('testnets'); setError(''); setMsg('');
    try {
      await bridge.setTestnets(enabled);
      onSettingsChange({ testnets_enabled: enabled });
      await onTestnetsChanged();
      setMsg(
        enabled
          ? 'Testnet aktif. Alamat dan portofolio dimuat ulang termasuk jaringan testnet.'
          : 'Testnet nonaktif. Alamat dan portofolio dimuat ulang tanpa jaringan testnet.',
      );
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const enableBiometric = async () => {
    setBusy('bio-enable'); setError(''); setMsg('');
    try {
      await bridge.biometricEnable(bioPassword);
      setBioPassword('');
      setBiometric(await bridge.biometricStatus());
      setMsg('Unlock biometrik aktif. Layar terkunci kini menawarkan tombol Unlock Biometrik.');
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const disableBiometric = async () => {
    setBusy('bio-disable'); setError(''); setMsg('');
    try {
      await bridge.biometricDisable();
      setBiometric(await bridge.biometricStatus());
      setMsg('Unlock biometrik nonaktif. Vault hanya bisa dibuka dengan kata sandi.');
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const rpcEntries = Object.entries(settings?.rpc_urls ?? {});

  return (
    <>
      <div className="card">
        <h2>Keamanan</h2>
        <button type="button" className="btn danger block" onClick={onLock}>
          <Icon d={ICONS.lock} /> Kunci Wallet Sekarang
        </button>
        <label className="field">
          <span>Auto-lock setelah tidak ada aktivitas</span>
          <select
            value={autoLockMinutes}
            disabled={busy === 'autolock'}
            onChange={(e) => void saveAutoLock(Number(e.target.value))}
          >
            {AUTO_LOCK_OPTIONS.map((o) => (
              <option key={o.minutes} value={o.minutes}>{o.label}</option>
            ))}
            {!AUTO_LOCK_OPTIONS.some((o) => o.minutes === autoLockMinutes) ? (
              <option value={autoLockMinutes}>{autoLockMinutes} menit</option>
            ) : null}
          </select>
        </label>

        <h3 className="subhead">Unlock Biometrik</h3>
        {biometric === null ? (
          <p className="muted">Memeriksa ketersediaan biometrik…</p>
        ) : !biometric.available ? (
          <div className="status-line">
            <span className="dot off" />
            <span>
              Biometrik tidak tersedia di perangkat ini (belum ada sidik jari/wajah
              terdaftar atau perangkat tidak mendukung). Vault dibuka dengan kata sandi.
            </span>
          </div>
        ) : biometric.enabled ? (
          <>
            <div className="status-line">
              <span className="dot ok" />
              <span>Unlock biometrik aktif di perangkat ini.</span>
            </div>
            <button type="button" className="btn ghost block" disabled={!!busy}
              onClick={() => void disableBiometric()}>
              {busy === 'bio-disable' ? 'Menonaktifkan…' : 'Nonaktifkan Unlock Biometrik'}
            </button>
          </>
        ) : (
          <>
            <p className="muted small-text">
              Aktifkan untuk membuka vault dengan sidik jari/wajah. Kata sandi tetap
              bisa dipakai kapan pun dan tetap diperlukan untuk menandatangani transaksi.
            </p>
            <label className="field">
              <span>Kata sandi vault untuk mengaktifkan</span>
              <input type="password" autoComplete="current-password" value={bioPassword}
                onChange={(e) => setBioPassword(e.target.value)} />
            </label>
            <button type="button" className="btn primary block"
              disabled={!!busy || !bioPassword}
              onClick={() => void enableBiometric()}>
              <Icon d={ICONS.fingerprint} />
              {busy === 'bio-enable' ? 'Mengaktifkan…' : 'Aktifkan Unlock Biometrik'}
            </button>
          </>
        )}
        {error ? <p className="error">{error}</p> : null}
        {msg ? <p className="ok-text">{msg}</p> : null}
      </div>

      <div className="card">
        <h2>Jaringan</h2>
        <label className="check-row toggle-row">
          <input
            type="checkbox"
            checked={settings?.testnets_enabled ?? false}
            disabled={busy === 'testnets' || !settings}
            onChange={(e) => void toggleTestnets(e.target.checked)}
          />
          <span>
            Tampilkan jaringan testnet
            <span className="muted small-text block-text">
              Disarankan untuk mencoba Kirim/Swap tanpa aset sungguhan. Mengubah ini
              memuat ulang alamat dan portofolio.
            </span>
          </span>
        </label>
        <h3 className="subhead">URL RPC per Jaringan</h3>
        {!settings ? (
          <p className="muted">Pengaturan belum termuat dari native.</p>
        ) : rpcEntries.length === 0 ? (
          <p className="muted">Native tidak melaporkan URL RPC yang bisa diubah.</p>
        ) : (
          rpcEntries.map(([networkId, savedUrl]) => (
            <div key={networkId}>
              <label className="field">
                <span>RPC {networkLabel(networkId)}</span>
                <input type="url" inputMode="url" autoCapitalize="none" autoCorrect="off"
                  spellCheck={false}
                  value={rpcDrafts[networkId] ?? ''}
                  onChange={(e) =>
                    setRpcDrafts((prev) => ({ ...prev, [networkId]: e.target.value }))
                  }
                  placeholder="https://…" />
              </label>
              <button type="button" className="btn small ghost"
                disabled={
                  !!busy ||
                  !(rpcDrafts[networkId] ?? '').trim() ||
                  (rpcDrafts[networkId] ?? '').trim() === savedUrl
                }
                onClick={() => void saveRpc(networkId)}>
                {busy === `rpc-${networkId}` ? 'Menyimpan…' : `Simpan RPC ${networkLabel(networkId)}`}
              </button>
            </div>
          ))
        )}
        <p className="muted small-text">
          RPC pihak ketiga dapat melihat alamat publik dan alamat IP-mu saat saldo
          dibaca. Gunakan endpoint yang kamu percaya.
        </p>
      </div>

      <div className="card">
        <h2>Relay MCP</h2>
        <RelayUrlForm
          key={relayUrl}
          relayUrl={relayUrl}
          onSaved={(url) => onSettingsChange({ relay_url: url })}
        />
        <p className="muted small-text">
          Menghubungkan/memutuskan relay dilakukan dari menu AI. Bila relay sedang
          terhubung, hubungkan ulang setelah mengganti URL.
        </p>
      </div>

      <Warning>
        Jangan pernah membagikan frasa pemulihan, kunci privat, atau kata sandi vault
        kepada siapa pun — termasuk yang mengaku tim NEXORA. Gunakan testnet terlebih
        dahulu, jangan simpan aset dalam jumlah besar, dan ingat aplikasi ini belum
        diaudit keamanan secara independen.
      </Warning>

      <div className="card">
        <h2>Tentang</h2>
        <div className="status-line">
          <Icon d={ICONS.shield} />
          <span>NEXORA Wallet versi {APP_VERSION}</span>
        </div>
        <p className="muted">
          Dompet kripto non-custodial multi-chain: saldo on-chain nyata, kirim dan
          swap dengan konfirmasi manual, token kustom dengan metadata dan inspector
          on-chain, serta AI Assistant read-only lewat relay MCP. Kunci privat dan
          frasa pemulihan tidak pernah meninggalkan perangkat; tidak ada server yang
          menyimpan aset atau kunci milikmu.
        </p>
        <p className="warn-text">
          Mulai dari testnet, jangan simpan aset besar, dan ingat versi ini belum
          melewati audit keamanan independen.
        </p>
      </div>
    </>
  );
}
