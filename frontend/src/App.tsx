import { useCallback, useEffect, useRef, useState } from 'react';
import QRCode from 'qrcode';
import {
  bridge,
  isNative,
  type Address,
  type AiDraft,
  type BiometricStatus,
  type CustomToken,
  type GaslessPreview,
  type GaslessStatus,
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
  type Contact,
  type RecipientCheck,
  type TokenMetadata,
  type WalletInfo,
  type WalletSettings,
  type WalletStatus,
} from './bridge';
import {
  ApprovalsSection, BackupSection, ContactsSection, NotificationsSection,
  SplTokensSection, Trc20TokensSection, WalletConnectSection, WalletManager,
  WalletSwitcher, WcProposalModal, WcRequestModal, contactName,
  type WcStatus,
} from './features';
import { networkMismatchWarning, parsePaymentQr, type ParsedPayment } from './qr';
import { detectBalanceChanges, snapshotFromAssets, type BalanceSnapshot } from './balance';
import { DEFAULT_WC_PROJECT_ID, caipChainToNetwork, personalSignParts } from './wc';
import type { WcManager, WcProposal, WcRequest, WcSessionInfo } from './walletconnect';
import {
  correctPrefixLength,
  isKnownWord,
  isOrderCorrect,
  shuffledIndices,
  splitPhrase,
  suggestWords,
} from './mnemonic';
import {
  AssetLogo, CopyButton, EVM_NETWORKS, Header, ICONS, Icon, KvRow,
  PortfolioChart, PriceChart, SigningGuardPanel, Sparkline,
  UnusualActivityBanner, Warning, directionLabel, errText,
  fmtDate, fmtUsd, networkLabel, notificationsState, notifyUser,
  USDT_CONTRACT, sanitizeErrorText, shortAddr, txStatusClass, txStatusLabel, watchTxStatus,
} from './ui';
import {
  analyzeCalldata, dustLabel, extractUnusualActivity, guardAcksSatisfied,
  isDustTx, mergeGuard, normalizeBackendGuard, type UnusualActivity,
} from './guard';

type Phase = 'loading' | 'browser' | 'error' | 'onboarding' | 'unlock' | 'main';
type OnboardingStep = 'choose' | 'create' | 'mnemonic' | 'confirm' | 'import';
type Page = 'dashboard' | 'assets' | 'send' | 'swap' | 'ai' | 'settings' | 'history';

const APP_VERSION = '1.2.0';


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
  const [wallets, setWallets] = useState<WalletInfo[]>([]);
  const [activeWalletId, setActiveWalletId] = useState<string | number | null>(null);
  const [activeWalletName, setActiveWalletName] = useState('');
  // WalletConnect (manager dibuat dinamis; request tampil sebagai modal global)
  const [wcStatus, setWcStatus] = useState<WcStatus>('off');
  const [wcError, setWcError] = useState('');
  const [wcSessions, setWcSessions] = useState<WcSessionInfo[]>([]);
  const [wcProposals, setWcProposals] = useState<WcProposal[]>([]);
  const [wcRequests, setWcRequests] = useState<WcRequest[]>([]);
  const [wcNewTopics, setWcNewTopics] = useState<string[]>([]);
  const wcKnownTopicsRef = useRef<Set<string> | null>(null);
  const [historyUnusual, setHistoryUnusual] = useState<UnusualActivity>({
    active: false, message: '',
  });
  const wcManagerRef = useRef<WcManager | null>(null);
  const wcProjectRef = useRef('');
  const addressesRef = useRef<Address[]>([]);
  addressesRef.current = addresses;
  const balanceSnapshotRef = useRef<BalanceSnapshot | null>(null);

  const relayUrl = settings?.relay_url ?? status?.relay_url ?? '';
  const autoLockMinutes = settings?.auto_lock_minutes ?? status?.auto_lock_minutes ?? 5;

  const applyWcSessions = useCallback((sessions: WcSessionInfo[]) => {
    const topics = sessions.map((x) => x.topic);
    if (wcKnownTopicsRef.current === null) {
      // Muatan pertama: sesi lama bukan "baru".
      wcKnownTopicsRef.current = new Set(topics);
    } else {
      const fresh = topics.filter((t) => !wcKnownTopicsRef.current?.has(t));
      if (fresh.length > 0) {
        setWcNewTopics((prev) => [...new Set([...prev, ...fresh])]);
      }
      wcKnownTopicsRef.current = new Set(topics);
    }
    setWcSessions(sessions);
  }, []);

  const unusualActivity: UnusualActivity = (() => {
    const fromPortfolio = extractUnusualActivity(portfolio);
    if (fromPortfolio.active) return fromPortfolio;
    const fromStatus = extractUnusualActivity(status);
    if (fromStatus.active) return fromStatus;
    if (historyUnusual.active) return historyUnusual;
    for (const tx of history) {
      const fromTx = extractUnusualActivity(tx);
      if (fromTx.active) return fromTx;
    }
    return { active: false, message: '' };
  })();

  const openSecurityCenter = useCallback(() => {
    setPage('settings');
    window.setTimeout(() => {
      document.getElementById('pusat-keamanan')
        ?.scrollIntoView({ behavior: 'smooth', block: 'start' });
    }, 80);
  }, []);

  const openApprovals = useCallback(() => {
    setPage('assets');
    window.setTimeout(() => {
      document.getElementById('approval-manager')
        ?.scrollIntoView({ behavior: 'smooth', block: 'start' });
    }, 80);
  }, []);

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
      setHistoryUnusual(extractUnusualActivity(res));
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

  const applyWalletList = useCallback(
    (list: WalletInfo[] | undefined, activeId?: string | number | null, activeName?: string | null) => {
      if (list) setWallets(list);
      const active = list?.find((w) => w.active) ??
        list?.find((w) => activeId !== undefined && activeId !== null && String(w.id) === String(activeId));
      if (activeId !== undefined) setActiveWalletId(activeId ?? active?.id ?? null);
      else if (active) setActiveWalletId(active.id);
      if (activeName) setActiveWalletName(activeName);
      else if (active) setActiveWalletName(active.name);
    },
    [],
  );

  const refreshWallets = useCallback(async () => {
    try {
      const res = await bridge.listWallets();
      applyWalletList(res.wallets, res.active_wallet_id);
    } catch {
      try {
        const st = await bridge.status();
        setStatus(st);
        applyWalletList(st.wallets, st.active_wallet_id, st.active_wallet_name);
      } catch {
        // daftar wallet bersifat pelengkap; alur utama tetap jalan
      }
    }
  }, [applyWalletList]);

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
    balanceSnapshotRef.current = null;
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
      balanceSnapshotRef.current = null;
      try {
        const loaded = await bridge.getSettings();
        setSettings(loaded);
        notificationsState.enabled = !!loaded.notifications_enabled;
        if (loaded.background_service_enabled) {
          // Pastikan foreground service jalan lagi setelah unlock/reboot app.
          void bridge.setBackgroundService(true, loaded.relay_url).catch(() => undefined);
        }
      } catch {
        // Nilai dari status awal tetap dipakai.
      }
      void refreshWallets();
      void refreshPortfolio();
      void refreshHistory(false);
    },
    [refreshHistory, refreshPortfolio, refreshWallets],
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
      applyWalletList(s.wallets, s.active_wallet_id, s.active_wallet_name);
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
  }, [applyWalletList, enterMain]);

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

  // Sinkron flag notifikasi global dari pengaturan.
  useEffect(() => {
    notificationsState.enabled = !!settings?.notifications_enabled;
  }, [settings?.notifications_enabled]);

  // Snapshot saldo terakhir (basis perbandingan polling berkala).
  useEffect(() => {
    if (portfolio) balanceSnapshotRef.current = snapshotFromAssets(portfolio.assets);
  }, [portfolio]);

  // Polling hemat saat background service aktif: cek saldo ~90 detik,
  // notifikasi hanya perubahan berarti (lihat balance.ts).
  const bgPolling = phase === 'main' && !!settings?.background_service_enabled;
  useEffect(() => {
    if (!bgPolling) return;
    let alive = true;
    const tick = async () => {
      try {
        const fresh = await bridge.getPortfolio();
        if (!alive) return;
        const prev = balanceSnapshotRef.current;
        const next = snapshotFromAssets(fresh.assets);
        if (prev) {
          for (const change of detectBalanceChanges(prev, next)) {
            notifyUser(
              change.direction === 'masuk'
                ? `Saldo ${change.symbol} bertambah`
                : `Saldo ${change.symbol} berkurang`,
              `${change.symbol} di ${networkLabel(change.networkId)}: ${change.from} menjadi ${change.to}` +
                (change.usdDelta !== null
                  ? ` (${change.usdDelta >= 0 ? '+' : '−'}$${Math.abs(change.usdDelta).toFixed(2)})`
                  : ''),
            );
          }
        }
        setPortfolio(fresh);
      } catch {
        // Polling berikutnya mencoba lagi; jangan ganggu UI.
      }
    };
    const timer = window.setInterval(() => void tick(), 90_000);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, [bgPolling]);

  // WalletConnect: Project ID setting pengguna, fallback bawaan Astr.
  const wcProjectId = settings?.wc_project_id?.trim() || DEFAULT_WC_PROJECT_ID;
  useEffect(() => {
    if (phase !== 'main') return;
    if (!wcProjectId) {
      setWcStatus('off');
      wcManagerRef.current = null;
      wcProjectRef.current = '';
      setWcSessions([]);
      return;
    }
    if (wcProjectRef.current === wcProjectId && wcManagerRef.current) return;
    let alive = true;
    setWcStatus('loading');
    setWcError('');
    void (async () => {
      try {
        const { createWcManager } = await import('./walletconnect');
        const manager = await createWcManager(
          wcProjectId,
          () =>
            addressesRef.current.find((a) => a.network_id === 'ethereum')?.address ??
            addressesRef.current.find((a) =>
              ['bnb', 'polygon'].includes(a.network_id),
            )?.address ??
            '',
          {
            onProposal: (proposal) =>
              setWcProposals((prev) =>
                prev.some((x) => x.id === proposal.id) ? prev : [...prev, proposal],
              ),
            onRequest: (request) =>
              setWcRequests((prev) =>
                prev.some((x) => x.id === request.id && x.topic === request.topic)
                  ? prev
                  : [...prev, request],
              ),
            onSessionsChanged: applyWcSessions,
            onError: (message) => setWcError(message),
          },
        );
        if (!alive) return;
        wcManagerRef.current = manager;
        wcProjectRef.current = wcProjectId;
        applyWcSessions(manager.listSessions());
        setWcStatus('ready');
      } catch (e) {
        if (!alive) return;
        wcManagerRef.current = null;
        wcProjectRef.current = '';
        setWcStatus('error');
        setWcError(
          `WalletConnect gagal dimuat/diaktifkan: ${errText(e)}. Periksa Project ID dan koneksi internet.`,
        );
      }
    })();
    return () => {
      alive = false;
    };
  }, [phase, wcProjectId, applyWcSessions]);

  const switchWallet = useCallback(
    async (wallet: WalletInfo, password: string) => {
      const res = await bridge.switchWallet(wallet.id, password);
      setActiveWalletId(wallet.id);
      setActiveWalletName(wallet.name);
      if (res.wallets) applyWalletList(res.wallets, wallet.id, wallet.name);
      setSelectedAsset(null);
      setSendPrefill(null);
      await enterMain(res.addresses);
    },
    [applyWalletList, enterMain],
  );

  const onWalletChanged = useCallback(async () => {
    // Setelah tambah/rename/hapus wallet: muat ulang semuanya.
    await refreshWallets();
    try {
      const { addresses: addrs } = await bridge.getAddresses();
      setAddresses(addrs);
    } catch {
      // Wallet aktif mungkin terhapus & vault terkunci: kunci UI.
      await lockNow('Wallet aktif berubah. Buka wallet untuk melanjutkan.');
      return;
    }
    balanceSnapshotRef.current = null;
    void refreshPortfolio();
    void refreshHistory(false);
  }, [lockNow, refreshHistory, refreshPortfolio, refreshWallets]);

  const wcApproveRequest = useCallback(async (request: WcRequest, password: string, meta?: { guardAcknowledged: boolean; peerUrl?: string }) => {
    const manager = wcManagerRef.current;
    if (!manager) throw new Error('WalletConnect belum aktif.');
    const network = caipChainToNetwork(request.chainId);
    if (!network) throw new Error(`Jaringan ${request.chainId} tidak didukung.`);
    let result: unknown;
    if (request.method === 'personal_sign') {
      const parts = personalSignParts(request.params);
      if (!parts) throw new Error('Parameter personal_sign tidak terbaca.');
      const res = await bridge.wcPersonalSign(parts.message, password, { guard_acknowledged: meta?.guardAcknowledged ?? false, dapp_name: request.peerName, dapp_domain: meta?.peerUrl, network_id: network });
      result = res.signature;
    } else if (request.method === 'eth_signTypedData_v4') {
      const params = Array.isArray(request.params) ? request.params : [];
      const typed = typeof params[1] === 'string' ? params[1] : JSON.stringify(params[1] ?? {});
      const res = await bridge.wcSignTypedData(typed, password, { guard_acknowledged: meta?.guardAcknowledged ?? false, dapp_name: request.peerName, dapp_domain: meta?.peerUrl, network_id: network });
      result = res.signature;
    } else if (request.method === 'eth_sendTransaction') {
      const tx = (Array.isArray(request.params) ? request.params[0] : request.params) as
        | Record<string, unknown>
        | undefined;
      if (!tx || typeof tx.to !== 'string') throw new Error('Parameter transaksi tidak terbaca.');
      let valueWei = '0';
      if (typeof tx.value === 'string' && tx.value.trim()) {
        valueWei = BigInt(tx.value.trim()).toString();
      }
      const res = await bridge.wcSendTransaction({
        network_id: network,
        to: tx.to,
        value_wei: valueWei,
        data: typeof tx.data === 'string' && tx.data ? tx.data : '0x',
        password,
        guard_acknowledged: meta?.guardAcknowledged ?? false,
        dapp_name: request.peerName,
        dapp_domain: meta?.peerUrl,
      });
      result = res.tx_hash;
      notifyUser('Transaksi dApp terkirim', `Tx ${shortAddr(res.tx_hash, 10, 6)} dikirim via WalletConnect.`);
      watchTxStatus(res.tx_hash, 'Transaksi dApp');
      void refreshPortfolio();
      void refreshHistory(true);
    } else {
      throw new Error(`Metode ${request.method} tidak didukung.`);
    }
    await manager.respondRequest(request.topic, request.id, result);
    setWcRequests((prev) => prev.filter((x) => !(x.id === request.id && x.topic === request.topic)));
  }, [refreshHistory, refreshPortfolio]);

  const wcRejectRequest = useCallback(async (request: WcRequest) => {
    const manager = wcManagerRef.current;
    if (manager) {
      await manager.rejectRequest(request.topic, request.id, 'Ditolak pengguna di NEXORA Wallet.');
    }
    setWcRequests((prev) => prev.filter((x) => !(x.id === request.id && x.topic === request.topic)));
  }, []);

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
        wallets={wallets}
        activeWalletId={activeWalletId}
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
          wallets={wallets}
          activeWalletId={activeWalletId}
          activeWalletName={activeWalletName}
          onSwitchWallet={switchWallet}
          portfolio={portfolio}
          portfolioBusy={portfolioBusy}
          portfolioError={portfolioError}
          onRefreshPortfolio={() => void refreshPortfolio()}
          history={history}
          historyBusy={historyBusy}
          historyError={historyError}
          onRefreshHistory={() => void refreshHistory(true)}
          onOpenHistory={() => setPage('history')}
          onOpenSecurity={openSecurityCenter}
          unusualActivity={unusualActivity}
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
          onExecuted={onTxExecuted}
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
          wcSessions={wcSessions}
          onOpenWcSettings={() => {
            setPage('settings');
            window.setTimeout(() => {
              document.getElementById('walletconnect')
                ?.scrollIntoView({ behavior: 'smooth', block: 'start' });
            }, 80);
          }}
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
                    notifications_enabled: false,
                    background_service_enabled: false,
                    wc_project_id: '',
                    ...patch,
                    trongrid_api_key: patch.trongrid_api_key ?? '',
                  },
            )
          }
          onTestnetsChanged={async () => {
            await refreshAddresses();
            await refreshPortfolio();
          }}
          onLock={() => void lockNow('Wallet dikunci manual.')}
          wallets={wallets}
          activeWalletId={activeWalletId}
          onSwitchWallet={switchWallet}
          onWalletChanged={onWalletChanged}
          onBackupImported={async () => {
            await refreshWallets();
            await lockNow(
              'Backup terimpor. Buka wallet dengan kata sandi wallet dari backup.',
            );
          }}
          onOpenApprovals={openApprovals}
          wcProjectId={settings?.wc_project_id?.trim() ?? ''}
          wcStatus={wcStatus}
          wcError={wcError}
          wcSessions={wcSessions}
          onSaveWcProjectId={async (id) => {
            await bridge.setWcProjectId(id);
            wcManagerRef.current = null;
            wcProjectRef.current = '';
            setSettings((prev) => (prev ? { ...prev, wc_project_id: id } : prev));
          }}
          onWcPair={async (uri) => {
            if (!wcManagerRef.current) throw new Error('WalletConnect belum aktif.');
            await wcManagerRef.current.pair(uri);
          }}
          onWcDisconnect={async (topic) => {
            if (!wcManagerRef.current) throw new Error('WalletConnect belum aktif.');
            await wcManagerRef.current.disconnect(topic);
            applyWcSessions(wcManagerRef.current.listSessions());
          }}
        />
      )}
      {page === 'history' && (
        <HistoryPage
          history={history}
          historyBusy={historyBusy}
          historyError={historyError}
          onRefresh={() => void refreshHistory(true)}
          onBack={() => setPage('dashboard')}
          unusualActivity={unusualActivity}
          onOpenSecurity={openSecurityCenter}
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
      {wcProposals[0] ? (
        <WcProposalModal
          proposal={wcProposals[0]}
          onApprove={async (id) => {
            if (!wcManagerRef.current) throw new Error('WalletConnect belum aktif.');
            await wcManagerRef.current.approveProposal(id);
            setWcProposals((prev) => prev.filter((x) => x.id !== id));
            applyWcSessions(wcManagerRef.current.listSessions());
          }}
          onReject={async (id) => {
            if (wcManagerRef.current) await wcManagerRef.current.rejectProposal(id);
            setWcProposals((prev) => prev.filter((x) => x.id !== id));
          }}
        />
      ) : wcRequests[0] ? (
        <WcRequestModal
          key={`${wcRequests[0].topic}-${wcRequests[0].id}`}
          request={wcRequests[0]}
          peerUrl={wcSessions.find((x) => x.topic === wcRequests[0].topic)?.peerUrl}
          isNewSession={wcNewTopics.includes(wcRequests[0].topic)}
          onApprove={async (req, password, meta) => {
            await wcApproveRequest(req, password, meta);
            setWcNewTopics((prev) => prev.filter((t) => t !== req.topic));
          }}
          onReject={async (req) => {
            await wcRejectRequest(req);
            setWcNewTopics((prev) => prev.filter((t) => t !== req.topic));
          }}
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
  const [walletName, setWalletName] = useState('');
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
      const res = await bridge.createWallet(password, wordCount, walletName.trim() || undefined);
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
      const res = await bridge.importWallet(slots.join(' '), password, walletName.trim() || undefined);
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
          <label className="field">
            <span>Nama wallet (opsional)</span>
            <input type="text" value={walletName}
              onChange={(e) => setWalletName(e.target.value)}
              placeholder="mis. Wallet Utama" />
          </label>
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
          <label className="field">
            <span>Nama wallet (opsional)</span>
            <input type="text" value={walletName}
              onChange={(e) => setWalletName(e.target.value)}
              placeholder="mis. Wallet Impor" />
          </label>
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

function Unlock({
  notice,
  wallets,
  activeWalletId,
  onDone,
}: {
  notice: string;
  wallets: WalletInfo[];
  activeWalletId: string | number | null;
  onDone: (addrs: Address[]) => void;
}) {
  const [password, setPassword] = useState('');
  const [selectedWalletId, setSelectedWalletId] = useState<string>(
    activeWalletId !== null ? String(activeWalletId) : '',
  );
  const selectedWallet =
    wallets.find((w) => String(w.id) === selectedWalletId) ??
    wallets.find((w) => w.active) ??
    wallets[0];
  const isActiveSelected =
    !selectedWallet ||
    String(selectedWallet.id) === String(activeWalletId) ||
    selectedWallet.active;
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
      const res = await bridge.unlock(
        password,
        selectedWallet ? selectedWallet.id : undefined,
      );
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
        {wallets.length > 1 ? (
          <label className="field">
            <span>Pilih wallet yang dibuka</span>
            <select
              value={selectedWallet ? String(selectedWallet.id) : ''}
              onChange={(e) => { setSelectedWalletId(e.target.value); setError(''); }}
            >
              {wallets.map((w) => (
                <option key={String(w.id)} value={String(w.id)}>
                  {w.name}{w.active ? ' (terakhir aktif)' : ''}
                </option>
              ))}
            </select>
          </label>
        ) : wallets.length === 1 ? (
          <p className="muted center-text">Wallet: {wallets[0].name}</p>
        ) : null}
        {biometric?.available && biometric.enabled && isActiveSelected ? (
          <button type="button" className="btn primary block big" disabled={bioBusy || busy}
            onClick={() => void submitBiometric()}>
            <Icon d={ICONS.fingerprint} />
            {bioBusy ? 'Menunggu biometrik…' : 'Unlock Biometrik'}
          </button>
        ) : null}
        {biometric?.available && biometric.enabled && !isActiveSelected ? (
          <p className="muted small-text">
            Unlock biometrik hanya untuk wallet terakhir aktif. Wallet ini dibuka
            dengan kata sandinya sendiri.
          </p>
        ) : null}
        <label className="field">
          <span>Kata sandi vault{selectedWallet ? ` (${selectedWallet.name})` : ''}</span>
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
        {['BTC', 'LTC', 'ETH', 'BNB', 'POL', 'SOL', 'TRX', 'USDT'].includes(
          asset.symbol.toUpperCase(),
        ) ? (
          <Sparkline symbol={asset.symbol.toUpperCase()} />
        ) : null}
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

        <PriceChart symbol={asset.symbol.toUpperCase()} />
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

type HistoryTxExt = HistoryTx & {
  is_dust?: boolean;
  spam_label?: string;
  from_address?: string;
  sender_known?: boolean;
  known_sender?: boolean;
  usd_value?: number;
  unusual_activity?: unknown;
};

function HistoryList({ transactions, limit }: { transactions: HistoryTx[]; limit?: number }) {
  // Dust/spam disembunyikan secara default (umpan address-poisoning);
  // toggle menampilkan terlabeli jelas. Alamat pengirim dust tidak pernah
  // ditawarkan sebagai kontak/tujuan dan tidak diberi tombol salin.
  const [hideDust, setHideDust] = useState(true);
  const all = transactions as HistoryTxExt[];
  const dustCount = all.filter((tx) => isDustTx(tx)).length;
  const visible = hideDust ? all.filter((tx) => !isDustTx(tx)) : all;
  const rows = limit ? visible.slice(0, limit) : visible;
  if (all.length === 0) {
    return <p className="muted">Belum ada transaksi tercatat.</p>;
  }
  return (
    <>
      {dustCount > 0 ? (
        <div className="dust-toggle-row">
          <span className="muted small-text">
            {dustCount} transaksi dust/spam {hideDust ? 'disembunyikan' : 'ditampilkan terlabeli'}.
            Dust adalah kiriman sangat kecil dari pengirim tak dikenal untuk
            memancingmu menyalin alamat yang mirip (address poisoning).
          </span>
          <button type="button" className="btn small ghost"
            aria-pressed={!hideDust}
            onClick={() => setHideDust((v) => !v)}>
            {hideDust ? `Tampilkan Dust (${dustCount})` : 'Sembunyikan Dust'}
          </button>
        </div>
      ) : null}
      {rows.length === 0 ? (
        <p className="muted">
          Semua transaksi tercatat adalah dust/spam dan sedang disembunyikan.
        </p>
      ) : rows.map((tx) => {
        const dust = isDustTx(tx);
        const unusual = extractUnusualActivity(tx);
        return (
          <div className={dust ? 'row-item dust-row' : 'row-item'} key={`${tx.id}-${tx.tx_hash}`}>
            <div className="row-main">
              <div className="row-title">
                {directionLabel(tx.direction)}
                <span className="muted"> · {networkLabel(tx.network_id)}</span>
                {dust ? <span className="chip warn approval-chip">Dust/spam</span> : null}
                {unusual.active ? (
                  <span className="chip danger approval-chip">Aktivitas tidak biasa</span>
                ) : null}
              </div>
              <div className="small-text">{tx.amount}</div>
              {dust ? (
                <div className="warn-text small-text">
                  {dustLabel(tx)}
                  {tx.from_address ? (
                    <span className="block-text muted">
                      Pengirim tak dikenal: {shortAddr(tx.from_address, 8, 6)} —
                      jangan salin, jangan jadikan kontak/tujuan kirim.
                    </span>
                  ) : null}
                </div>
              ) : null}
              {unusual.active ? (
                <div className="error small-text">{unusual.message}</div>
              ) : null}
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
        );
      })}
    </>
  );
}

function Dashboard({
  wallets,
  activeWalletId,
  activeWalletName,
  onSwitchWallet,
  portfolio,
  portfolioBusy,
  portfolioError,
  onRefreshPortfolio,
  history,
  historyBusy,
  historyError,
  onRefreshHistory,
  onOpenHistory,
  onOpenSecurity,
  unusualActivity,
  onTapAsset,
}: {
  wallets: WalletInfo[];
  activeWalletId: string | number | null;
  activeWalletName: string;
  onSwitchWallet: (wallet: WalletInfo, password: string) => Promise<void>;
  portfolio: Portfolio | null;
  portfolioBusy: boolean;
  portfolioError: string;
  onRefreshPortfolio: () => void;
  history: HistoryTx[];
  historyBusy: boolean;
  historyError: string;
  onRefreshHistory: () => void;
  onOpenHistory: () => void;
  onOpenSecurity: () => void;
  unusualActivity: UnusualActivity;
  onTapAsset: (asset: PortfolioAsset) => void;
}) {
  return (
    <>
      <UnusualActivityBanner
        activity={unusualActivity}
        onOpenHistory={onOpenHistory}
        onOpenSecurity={onOpenSecurity}
      />
      <WalletSwitcher
        wallets={wallets}
        activeWalletId={activeWalletId}
        activeWalletName={activeWalletName}
        onSwitch={onSwitchWallet}
      />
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
        <PortfolioChart refreshKey={portfolio?.updated_at ?? 'awal'} />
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
  unusualActivity,
  onOpenSecurity,
}: {
  history: HistoryTx[];
  historyBusy: boolean;
  historyError: string;
  onRefresh: () => void;
  onBack: () => void;
  unusualActivity: UnusualActivity;
  onOpenSecurity: () => void;
}) {
  return (
    <div className="card">
      <h2>Riwayat Transaksi</h2>
      <UnusualActivityBanner
        activity={unusualActivity}
        onOpenSecurity={onOpenSecurity}
      />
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
  onExecuted,
}: {
  addresses: Address[];
  portfolio: Portfolio | null;
  portfolioBusy: boolean;
  portfolioError: string;
  onRefreshPortfolio: () => void;
  onTapAsset: (asset: PortfolioAsset) => void;
  onSendToken: (networkId: string, contract: string, symbol: string) => void;
  onExecuted: () => void;
}) {
  const solAddress = addresses.find((a) => a.network_id === 'solana')?.address ?? '';
  const tronAddress = addresses.find((a) => a.network_id === 'tron')?.address ?? '';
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
      <SplTokensSection receiveAddress={solAddress} onExecuted={onExecuted} />
      <Trc20TokensSection receiveAddress={tronAddress} onExecuted={onExecuted} />
      <ApprovalsSection onExecuted={onExecuted} />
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
  const [preview, setPreview] = useState<SendPreview | GaslessPreview | null>(null);
  const [sendMode, setSendMode] = useState<'normal' | 'gasless'>('normal');
  const [gaslessStatus, setGaslessStatus] = useState<GaslessStatus | null>(null);
  const [delegationAck, setDelegationAck] = useState(false);
  const [password, setPassword] = useState('');
  const [confirmed, setConfirmed] = useState(false);
  const [guardAcks, setGuardAcks] = useState<Record<string, boolean>>({});
  const [result, setResult] = useState<SendResult | null>(null);
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');
  // v1.1.0: QR, kontak, anti-poisoning
  const [contacts, setContacts] = useState<Contact[]>([]);
  const [qrWarnings, setQrWarnings] = useState<string[]>([]);
  const [qrTokenOption, setQrTokenOption] = useState<SendAssetOption | null>(null);
  const [showPasteQr, setShowPasteQr] = useState(false);
  const [pasteQr, setPasteQr] = useState('');
  const [recipientCheck, setRecipientCheck] = useState<RecipientCheck | null>(null);
  const [poisonAck, setPoisonAck] = useState(false);
  const [saveContactName, setSaveContactName] = useState('');
  const [contactSaved, setContactSaved] = useState('');

  useEffect(() => {
    bridge.gaslessStatus()
      .then((res) => setGaslessStatus(res))
      .catch(() => setGaslessStatus(null));
  }, []);

  useEffect(() => {
    bridge.listContacts()
      .then((res) => setContacts(res.contacts))
      .catch(() => setContacts([]));
  }, []);

  useEffect(() => {
    // Portofolio bisa termuat setelah halaman dibuka; pastikan pilihan valid.
    if (allOptions.length > 0 && !allOptions.some((o) => o.key === selectedKey)) {
      setSelectedKey(prefillMatch?.key ?? allOptions[0].key);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [portfolio]);

  const selected = allOptions.find((o) => o.key === selectedKey) ?? null;
  const gaslessEligible = !!selected &&
    selected.symbol.toUpperCase() === 'USDT' &&
    !!USDT_CONTRACT[selected.network_id] &&
    selected.contract_address?.toLowerCase() === USDT_CONTRACT[selected.network_id].toLowerCase();
  const effectiveSendMode = gaslessEligible ? sendMode : 'normal';
  const gaslessPreview = preview && 'gasless' in preview && preview.gasless
    ? preview as GaslessPreview
    : null;
  const amountValid = /^\d+(\.\d+)?$/.test(amount.trim()) && Number(amount) > 0;

  const invalidate = () => {
    setPreview(null);
    setConfirmed(false);
    setGuardAcks({});
    setResult(null);
    setPoisonAck(false);
    setDelegationAck(false);
  };

  // Signing Guard kirim: guard backend di pratinjau bila ada; fallback lokal
  // ringkasan transfer (risiko rendah = tanpa checkbox tambahan).
  const sendAssessment = preview
    ? mergeGuard(normalizeBackendGuard(preview), (() => {
        const local = analyzeCalldata({ to: preview.to, data: '0x' });
        local.summary = {
          function_name: `Kirim ${preview.symbol} di ${preview.network_name}`,
          token: preview.symbol,
          amount_display: `${preview.amount_display} ${preview.symbol}`,
          to: preview.to,
          native_value_display: preview.total_display,
        };
        return local;
      })())
    : null;

  const poisoningText = (() => {
    const w = recipientCheck?.poisoning_warning;
    if (!w) return '';
    if (typeof w === 'string') return w;
    const similar = contactName(recipientCheck?.similar_contact);
    return similar
      ? `Alamat ini sangat mirip kontak "${similar}" tetapi TIDAK sama. Ini pola address poisoning: penipu membuat alamat yang awal/akhirnya mirip agar kamu salah salin.`
      : 'Alamat ini mirip alamat yang dikenal tetapi tidak sama persis. Ini pola address poisoning.';
  })();

  // Cek penerima (validasi + poisoning) dengan debounce saat alamat/jaringan berubah.
  useEffect(() => {
    setRecipientCheck(null);
    setPoisonAck(false);
    if (!selected || to.trim().length < 8) return;
    let alive = true;
    const timer = window.setTimeout(() => {
      bridge.checkRecipient(to.trim(), selected.network_id)
        .then((res) => { if (alive) setRecipientCheck(res); })
        .catch(() => { if (alive) setRecipientCheck(null); });
    }, 600);
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [to, selected?.network_id]);

  const applyParsedQr = (parsed: ParsedPayment) => {
    const warnings = [...parsed.warnings];
    if (selected) {
      const mismatch = networkMismatchWarning(parsed, selected.network_id, networkLabel);
      if (mismatch) warnings.push(mismatch);
    }
    setTo(parsed.address);
    if (parsed.amount) setAmount(parsed.amount);
    if (parsed.label) warnings.push(`Label dari QR: ${parsed.label}`);
    if (parsed.amountRaw && !parsed.amount) {
      warnings.push(`Jumlah mentah dari QR: ${parsed.amountRaw} (satuan terkecil token). Isi jumlah desimal manual setelah memastikan desimal tokennya.`);
    }
    // Token transfer EIP-681: tawarkan pilihan aset tokennya, jangan ganti diam-diam.
    let tokenOption: SendAssetOption | null = null;
    if (parsed.tokenContract) {
      tokenOption =
        allOptions.find(
          (o) => o.contract_address?.toLowerCase() === parsed.tokenContract?.toLowerCase(),
        ) ?? null;
      if (!tokenOption) {
        warnings.push(
          `Token contract ${shortAddr(parsed.tokenContract, 10, 8)} belum ada di daftar asetmu. Tambahkan dulu lewat Token Kustom di menu Aset, atau pastikan aset terpilih memang token itu.`,
        );
      } else if (selected && tokenOption.key !== selected.key) {
        warnings.push(
          `QR ini untuk token ${tokenOption.symbol} di ${tokenOption.network_name}, sedangkan aset terpilih ${selected.symbol} di ${selected.network_name}. Aset tidak diganti otomatis.`,
        );
      }
    }
    if (parsed.splTokenMint) {
      warnings.push('Untuk token SPL ini, gunakan bagian Token SPL di menu Aset.');
    }
    setQrTokenOption(tokenOption && tokenOption.key !== selectedKey ? tokenOption : null);
    setQrWarnings(warnings);
    invalidate();
  };

  const applyQrText = (text: string) => {
    const parsed = parsePaymentQr(text);
    if (!parsed) {
      setError(
        'QR/teks ini tidak terbaca sebagai alamat atau URI pembayaran yang didukung (alamat polos, ethereum:, bitcoin:, solana:, tron:). Periksa lagi sumber QR-nya.',
      );
      return;
    }
    setError('');
    applyParsedQr(parsed);
  };

  const scanQr = async () => {
    setBusy('scan'); setError('');
    try {
      const res = await bridge.scanQr();
      if (res.cancelled) return;
      if (res.error || !res.text) {
        setError(res.error || 'QR tidak terbaca. Coba lagi atau tempel teks QR manual.');
        return;
      }
      applyQrText(res.text);
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const runPreview = async () => {
    if (!selected) return;
    setBusy('preview'); setError(''); setResult(null);
    try {
      // Cek ulang penerima tepat sebelum pratinjau (anti-poisoning).
      const check = await bridge.checkRecipient(to.trim(), selected.network_id)
        .catch(() => recipientCheck);
      if (check) setRecipientCheck(check);
      if (check && !check.valid) {
        setError('Alamat tujuan tidak valid untuk jaringan ini. Periksa lagi alamatnya.');
        return;
      }
      if (check?.poisoning_warning && !poisonAck) {
        setError(
          'Peringatan address poisoning di bawah harus kamu baca dan centang pengakuannya sebelum pratinjau dibuat.',
        );
        return;
      }
    } finally {
      setBusy('');
    }
    setBusy('preview');
    try {
      const args = {
        network_id: selected.network_id,
        contract_address: selected.contract_address,
        to: to.trim(),
        amount: amount.trim(),
      };
      const res = effectiveSendMode === 'gasless'
        ? await bridge.gaslessPreview(args)
        : await bridge.sendPreview(args);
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
      const args = {
        network_id: selected.network_id,
        contract_address: selected.contract_address,
        to: to.trim(),
        amount: amount.trim(),
        password,
      };
      const res = gaslessPreview
        ? await bridge.gaslessExecute({
            ...args,
            approved_max_fee_raw: gaslessPreview.fee_raw,
            delegation_acknowledged: delegationAck,
          })
        : await bridge.sendExecute(args);
      setResult(res);
      setPassword('');
      setConfirmed(false);
      setContactSaved('');
      notifyUser(
        `Kirim ${selected.symbol} terkirim`,
        `${amount.trim()} ${selected.symbol} dikirim ke ${shortAddr(to.trim(), 8, 6)} di ${selected.network_name}.`,
      );
      watchTxStatus(res.tx_hash, `Kirim ${selected.symbol}`);
      onExecuted();
    } catch (e) {
      setError(errText(e));
      notifyUser(`Kirim ${selected.symbol} gagal`, errText(e));
    } finally {
      setBusy('');
    }
  };

  const saveAsContact = async () => {
    if (!selected) return;
    setBusy('save-contact'); setError('');
    try {
      await bridge.addContact({
        name: saveContactName.trim(),
        address: to.trim(),
        network: selected.network_id,
      });
      const res = await bridge.listContacts().catch(() => null);
      if (res) setContacts(res.contacts);
      setContactSaved(`Alamat tersimpan sebagai kontak "${saveContactName.trim()}".`);
      setSaveContactName('');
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
          {gaslessEligible ? (
            <div className="inspect-box">
              <h3 className="subhead">Cara Bayar Gas</h3>
              <label className="check-row">
                <input type="radio" name="send-mode" checked={sendMode === 'normal'}
                  onChange={() => { setSendMode('normal'); invalidate(); }} />
                <span>
                  Kirim biasa — gas dibayar koin native jaringan ini
                  ({selected.network_id === 'bnb' ? 'BNB' : selected.network_id === 'polygon' ? 'POL' : 'ETH'}).
                </span>
              </label>
              <label className="check-row">
                <input type="radio" name="send-mode" checked={sendMode === 'gasless'}
                  disabled={!gaslessStatus?.configured}
                  onChange={() => { setSendMode('gasless'); invalidate(); }} />
                <span>
                  Gasless Pimlico — tanpa koin native; ongkos gas dipotong langsung
                  dari USDT yang sama (termasuk markup Pimlico 10%). Saldo harus cukup
                  untuk jumlah kirim + ongkos, jadi jangan kirim seluruh saldo.
                </span>
              </label>
              {!gaslessStatus?.configured ? (
                <p className="warn-text">
                  Gasless belum aktif: isi API key Pimlico di Pengaturan (bagian
                  Gasless Pimlico) terlebih dahulu. Kirim biasa tetap bisa bila kamu
                  punya koin native untuk gas.
                </p>
              ) : (
                <p className="muted small-text">
                  Quote ongkos USDT ditampilkan di pratinjau dan berlaku 10 menit.
                  Bila ongkos naik melewati maksimum yang kamu setujui, transaksi
                  dibatalkan dan kamu diminta pratinjau ulang.
                </p>
              )}
            </div>
          ) : null}
          <div className="btn-row">
            <button type="button" className="btn ghost" disabled={!!busy}
              onClick={() => void scanQr()}>
              <Icon d={ICONS.qr} />
              {busy === 'scan' ? 'Membuka kamera…' : 'Scan QR Pembayaran'}
            </button>
            <button type="button" className="btn ghost" disabled={!!busy}
              onClick={() => setShowPasteQr((v) => !v)}>
              Tempel Teks QR/URI
            </button>
          </div>
          {showPasteQr ? (
            <div className="paste-box">
              <label className="field">
                <span>Tempel alamat atau URI pembayaran (ethereum:/bitcoin:/solana:/tron:)</span>
                <textarea rows={3} autoCapitalize="none" autoCorrect="off" spellCheck={false}
                  value={pasteQr} onChange={(e) => setPasteQr(e.target.value)}
                  placeholder="ethereum:0x…@56?value=… atau alamat polos" />
              </label>
              <button type="button" className="btn primary block" disabled={!pasteQr.trim()}
                onClick={() => { applyQrText(pasteQr.trim()); setPasteQr(''); setShowPasteQr(false); }}>
                Isi dari Teks Ini
              </button>
            </div>
          ) : null}
          {qrWarnings.length > 0 ? (
            <div className="warn-box" role="alert">
              <Icon d={ICONS.alert} />
              <div>
                {qrWarnings.map((w, i) => <p key={i} className="qr-warning-line">{w}</p>)}
                {qrTokenOption ? (
                  <button type="button" className="btn small primary"
                    onClick={() => {
                      setSelectedKey(qrTokenOption.key);
                      setQrTokenOption(null);
                      invalidate();
                    }}>
                    Pilih Aset {qrTokenOption.symbol} ({qrTokenOption.network_name})
                  </button>
                ) : null}
              </div>
            </div>
          ) : null}
          {contacts.length > 0 ? (
            <label className="field">
              <span>Pilih dari buku alamat</span>
              <select
                value=""
                onChange={(e) => {
                  const c = contacts.find((x) => String(x.id) === e.target.value);
                  if (!c) return;
                  setTo(c.address);
                  setQrWarnings(
                    selected && c.network !== selected.network_id
                      ? [`Kontak "${c.name}" tercatat untuk jaringan ${networkLabel(c.network)}, tetapi aset terpilih di ${selected.network_name}. Aset tidak diganti otomatis — periksa jaringannya.`]
                      : [],
                  );
                  invalidate();
                }}
              >
                <option value="">— pilih kontak —</option>
                {contacts.map((c) => (
                  <option key={String(c.id)} value={String(c.id)}>
                    {c.name} · {networkLabel(c.network)} · {shortAddr(c.address, 8, 6)}
                  </option>
                ))}
              </select>
            </label>
          ) : null}
          <label className="field">
            <span>Alamat tujuan</span>
            <input type="text" autoCapitalize="none" autoCorrect="off" spellCheck={false}
              value={to}
              onChange={(e) => { setTo(e.target.value); invalidate(); }}
              placeholder="Alamat penerima di jaringan yang sama" />
          </label>
          {recipientCheck && to.trim().length >= 8 ? (
            poisoningText ? (
              <div className="danger-box" role="alert">
                <div className="danger-box-title">
                  <Icon d={ICONS.alert} /> PERINGATAN ADDRESS POISONING
                </div>
                <p>{poisoningText}</p>
                <p className="mono break small-text">Alamat tujuan: {to.trim()}</p>
                <p>
                  Bandingkan SELURUH karakter alamat ini dengan alamat asli dari
                  sumber tepercaya (bukan dari riwayat transaksi). Bila ragu,
                  batalkan dan pilih alamat dari buku alamatmu.
                </p>
                <label className="check-row">
                  <input type="checkbox" checked={poisonAck}
                    onChange={(e) => setPoisonAck(e.target.checked)} />
                  <span>
                    Saya sudah membandingkan seluruh alamat ini dengan sumber
                    tepercaya dan yakin ini alamat yang benar.
                  </span>
                </label>
              </div>
            ) : recipientCheck.known_contact ? (
              <p className="ok-text">
                Alamat ini cocok dengan kontak "{contactName(recipientCheck.known_contact)}"
                di buku alamatmu.
              </p>
            ) : !recipientCheck.valid ? (
              <p className="error">Alamat ini tidak valid untuk jaringan {selected?.network_name}.</p>
            ) : (
              <p className="muted small-text">
                Alamat valid untuk jaringan ini dan tidak mirip kontak tersimpan.
                Tetap periksa seluruh karakternya.
              </p>
            )
          ) : null}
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
            disabled={
              !!busy || !selected || !to.trim() || !amountValid ||
              (!!poisoningText && !poisonAck) ||
              (recipientCheck !== null && !recipientCheck.valid)
            }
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
          {gaslessPreview ? (
            <>
              <KvRow label="Saldo USDT">{gaslessPreview.balance_display} USDT</KvRow>
              <KvRow label="Ongkos gas maks">{gaslessPreview.fee_display_raw} USDT</KvRow>
              <KvRow label="Total potong maks">
                {gaslessPreview.amount_display} + {gaslessPreview.fee_display_raw} USDT
              </KvRow>
              <KvRow label="Sisa setelah potong maks">{gaslessPreview.remaining_display} USDT</KvRow>
              <KvRow label="Paymaster Pimlico">
                <span className="mono break">{gaslessPreview.paymaster}</span>
              </KvRow>
              <p className="muted small-text">
                Quote berlaku 10 menit. Biaya aktual bisa lebih kecil dari maksimum;
                approval ke paymaster hanya persis ongkos maksimum ini, tidak unlimited,
                dan tercatat di Approval Manager.
              </p>
              {gaslessPreview.needs_delegation ? (
                <div className="warn-box" role="alert">
                  <div>
                    <p>
                      <strong>Delegasi EIP-7702 pertama.</strong> Alamat dan saldo USDT-mu
                      tetap sama, tetapi akunmu akan didelegasikan ke kontrak smart
                      account Simple7702Account agar Pimlico bisa membayar gas:
                    </p>
                    <p className="mono break small-text">
                      {gaslessPreview.delegation_implementation}
                    </p>
                    <p>
                      Delegasi ini menetap sampai kamu mencabutnya di Pengaturan
                      (mencabut butuh sedikit koin native). Signing Guard hanya
                      mengizinkan alamat delegasi di atas; jangan pernah menyetujui
                      delegasi ke alamat lain dari situs/aplikasi mana pun.
                    </p>
                    <label className="check-row">
                      <input type="checkbox" checked={delegationAck}
                        onChange={(e) => setDelegationAck(e.target.checked)} />
                      <span>
                        Saya paham dan menyetujui delegasi EIP-7702 ke
                        Simple7702Account di atas untuk kiriman gasless ini.
                      </span>
                    </label>
                  </div>
                </div>
              ) : null}
            </>
          ) : null}
          {preview.warnings.map((w, i) => (
            <p className="warn-text" key={i}>{w}</p>
          ))}
          {sendAssessment ? (
            <SigningGuardPanel
              assessment={sendAssessment}
              acks={guardAcks}
              onAckChange={(text, checked) =>
                setGuardAcks((prev) => ({ ...prev, [text]: checked }))}
            />
          ) : null}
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
          {sendAssessment?.blocked ? (
            <p className="error">
              Pengiriman diblokir pemeriksaan keamanan. Periksa kembali alamat,
              token, dan jaringan; jangan lanjutkan dari tautan/QR yang mencurigakan.
            </p>
          ) : (
            <button type="button" className="btn primary block big"
              disabled={!!busy || !confirmed || !password ||
                (!!gaslessPreview?.needs_delegation && !delegationAck) ||
                (sendAssessment ? !guardAcksSatisfied(sendAssessment, guardAcks) : false)}
              onClick={() => void execute()}>
              {busy === 'execute'
                ? 'Mengirim…'
                : gaslessPreview
                  ? `Kirim Gasless ${preview.amount_display} ${preview.symbol}`
                  : `Kirim ${preview.amount_display} ${preview.symbol}`}
            </button>
          )}
        </div>
      ) : null}

      {result ? (
        <div className="inspect-box">
          <h3 className="subhead ok-text">Transaksi Terkirim</h3>
          <KvRow label="Status">{txStatusLabel(result.status)}</KvRow>
          <KvRow label="Tx hash"><span className="mono break">{result.tx_hash}</span></KvRow>
          {result.gasless ? (
            <>
              {result.fee_display ? <KvRow label="Ongkos gas">{result.fee_display}</KvRow> : null}
              {result.user_op_hash ? (
                <KvRow label="UserOperation hash">
                  <span className="mono break">{result.user_op_hash}</span>
                </KvRow>
              ) : null}
              {result.status === 'pending' ? (
                <p className="warn-text">
                  UserOperation sudah diterima Pimlico tetapi belum terkonfirmasi
                  saat pemeriksaan selesai. Pantau Riwayat/explorer; jangan kirim ulang
                  sebelum statusnya jelas.
                </p>
              ) : null}
            </>
          ) : null}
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
          {contactSaved ? (
            <p className="ok-text">{contactSaved}</p>
          ) : recipientCheck?.known_contact ? null : (
            <div className="inspect-box">
              <h4 className="subhead">Simpan Alamat Ini sebagai Kontak?</h4>
              <p className="muted small-text">
                Kontak tersimpan membantu mendeteksi address poisoning pada
                kiriman berikutnya ke alamat yang mirip.
              </p>
              <label className="field">
                <span>Nama kontak</span>
                <input type="text" value={saveContactName}
                  onChange={(e) => setSaveContactName(e.target.value)}
                  placeholder="mis. Dompet teman" />
              </label>
              <button type="button" className="btn ghost block"
                disabled={!!busy || !saveContactName.trim()}
                onClick={() => void saveAsContact()}>
                <Icon d={ICONS.book} />
                {busy === 'save-contact' ? 'Menyimpan…' : 'Simpan ke Buku Alamat'}
              </button>
            </div>
          )}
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
  const [guardAcks, setGuardAcks] = useState<Record<string, boolean>>({});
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
      setGuardAcks({});
      setConfirmed(false);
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
      notifyUser(
        'Swap terkirim',
        `Swap ke ${quote?.symbol_out ?? 'token tujuan'} di ${net.label} terkirim ke jaringan.`,
      );
      watchTxStatus(res.tx_hash, 'Swap');
      onExecuted();
    } catch (e) {
      setError(errText(e));
      notifyUser('Swap gagal', errText(e));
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
          {(() => {
            const local = analyzeCalldata({ to: quote.router, data: '0x' });
            local.summary = {
              function_name: `Swap ${quote.symbol_in} ke ${quote.symbol_out} via ${quote.dex}`,
              token: `${quote.symbol_in} → ${quote.symbol_out}`,
              amount_display: `Estimasi diterima ${quote.amount_out_display} ${quote.symbol_out} (min ${quote.min_received_display})`,
              spender: quote.needs_approval ? quote.router : undefined,
              contract: quote.router,
            };
            if (quote.needs_approval) {
              local.findings = [{
                code: 'swap_needs_approval',
                severity: 'warn',
                title: 'Swap memerlukan approval token ke router',
                detail:
                  'Akan ada transaksi approve terpisah sebelum swap. Approval tercatat di Approval Manager; cabut di sana setelah selesai bila router tidak lagi dipakai. Bila approval yang diminta ternyata unlimited, guard akan menandainya risiko tinggi.',
              }];
              local.risk = 'medium';
            }
            const assessment = mergeGuard(normalizeBackendGuard(quote), local);
            return (
              <SigningGuardPanel
                assessment={assessment}
                acks={guardAcks}
                onAckChange={(text, checked) =>
                  setGuardAcks((prev) => ({ ...prev, [text]: checked }))}
              />
            );
          })()}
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
          {(() => {
            const backend = normalizeBackendGuard(quote);
            if (backend?.blocked) {
              return (
                <p className="error">
                  Swap diblokir pemeriksaan keamanan. Minta quote ulang atau
                  periksa router/token; jangan lanjutkan bila sumbernya mencurigakan.
                </p>
              );
            }
            return (
              <button type="button" className="btn primary block big"
                disabled={!!busy || !confirmed || !password ||
                  (backend ? !guardAcksSatisfied(backend, guardAcks) : false)}
                onClick={() => void execute()}>
                {busy === 'execute' ? 'Menjalankan swap…' : `Swap ke ${quote.symbol_out}`}
              </button>
            );
          })()}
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
  wcSessions,
  onOpenWcSettings,
}: {
  relayUrl: string;
  onRelaySaved: (url: string) => void;
  onReviewDraft: (draft: AiDraft) => void;
  wcSessions: WcSessionInfo[];
  onOpenWcSettings: () => void;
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
      {wcSessions.length > 0 ? (
        <div className="warn-box" role="alert">
          <Icon d={ICONS.alert} />
          <div>
            <strong>{wcSessions.length} sesi WalletConnect masih aktif</strong> (
            {wcSessions.map((x) => x.peerName).join(', ')}). dApp terhubung bisa
            meminta tanda tangan kapan pun; putuskan sesi yang sudah tidak dipakai.
            <div className="btn-row">
              <button type="button" className="btn small ghost" onClick={onOpenWcSettings}>
                Kelola Sesi WalletConnect
              </button>
            </div>
          </div>
        </div>
      ) : null}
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

/* ---------------- Pusat Keamanan v1.1.1 ---------------- */

const SECURITY_CHECKLIST_KEY = 'nexora-security-checklist-v1';

interface SecurityLocalChecks {
  backup: boolean;
  phraseOffline: boolean;
  separateWallets: boolean;
  // Anti-malware HP (edukasi, dicentang manual)
  installResmi: boolean;
  playProtect: boolean;
  noAccessibility: boolean;
  overlayClipboard: boolean;
  phraseNoCloud: boolean;
  androidUpdate: boolean;
  bigWalletSeparateDevice: boolean;
}

function loadSecurityChecks(): SecurityLocalChecks {
  try {
    const raw = window.localStorage.getItem(SECURITY_CHECKLIST_KEY);
    if (raw) {
      const parsed = JSON.parse(raw) as Partial<SecurityLocalChecks>;
      return {
        backup: parsed.backup === true,
        phraseOffline: parsed.phraseOffline === true,
        separateWallets: parsed.separateWallets === true,
        installResmi: parsed.installResmi === true,
        playProtect: parsed.playProtect === true,
        noAccessibility: parsed.noAccessibility === true,
        overlayClipboard: parsed.overlayClipboard === true,
        phraseNoCloud: parsed.phraseNoCloud === true,
        androidUpdate: parsed.androidUpdate === true,
        bigWalletSeparateDevice: parsed.bigWalletSeparateDevice === true,
      };
    }
  } catch {
    // localStorage tidak tersedia: checklist lokal mulai kosong.
  }
  return {
    backup: false, phraseOffline: false, separateWallets: false,
    installResmi: false, playProtect: false, noAccessibility: false,
    overlayClipboard: false, phraseNoCloud: false, androidUpdate: false,
    bigWalletSeparateDevice: false,
  };
}

function scrollToId(id: string) {
  document.getElementById(id)?.scrollIntoView({ behavior: 'smooth', block: 'start' });
}

function SecurityCenter({
  autoLockMinutes,
  biometric,
  wcSessions,
  onDisconnectWc,
  onOpenApprovals,
  onEnableAutoLock,
}: {
  autoLockMinutes: number;
  biometric: BiometricStatus | null;
  wcSessions: WcSessionInfo[];
  onDisconnectWc: (topic: string) => Promise<void>;
  onOpenApprovals: () => void;
  onEnableAutoLock: () => Promise<void>;
}) {
  const [checks, setChecks] = useState<SecurityLocalChecks>(loadSecurityChecks);
  const [approvalsInfo, setApprovalsInfo] = useState<
    { total: number; unlimited: number } | 'error' | null
  >(null);
  const [busy, setBusy] = useState('');
  const [msg, setMsg] = useState('');
  const [error, setError] = useState('');
  const [showEmergency, setShowEmergency] = useState(false);

  useEffect(() => {
    let alive = true;
    bridge.listApprovals()
      .then((res) => {
        if (!alive) return;
        const list = res.approvals ?? [];
        setApprovalsInfo({
          total: list.length,
          unlimited: list.filter((a) => a.unlimited).length,
        });
      })
      .catch(() => { if (alive) setApprovalsInfo('error'); });
    return () => { alive = false; };
  }, []);

  const setCheck = (key: keyof SecurityLocalChecks, value: boolean) => {
    setChecks((prev) => {
      const next = { ...prev, [key]: value };
      try {
        window.localStorage.setItem(SECURITY_CHECKLIST_KEY, JSON.stringify(next));
      } catch {
        // tetap tampil selama sesi ini
      }
      return next;
    });
  };

  const disconnectAll = async () => {
    setBusy('dc-all'); setError(''); setMsg('');
    try {
      for (const session of wcSessions) {
        await onDisconnectWc(session.topic);
      }
      setMsg('Semua sesi WalletConnect diputuskan. dApp harus pairing ulang untuk terhubung lagi.');
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const autoLockOk = autoLockMinutes > 0;
  const biometricOk = biometric?.enabled === true;
  const wcOk = wcSessions.length === 0;
  const approvalsOk =
    approvalsInfo !== null && approvalsInfo !== 'error' && approvalsInfo.unlimited === 0;
  const scored: boolean[] = [
    autoLockOk,
    wcOk,
    checks.backup,
    checks.phraseOffline,
    checks.separateWallets,
    checks.installResmi,
    checks.playProtect,
    checks.noAccessibility,
    checks.overlayClipboard,
    checks.phraseNoCloud,
    checks.androidUpdate,
    checks.bigWalletSeparateDevice,
  ];
  if (biometric?.available) scored.push(biometricOk);
  if (approvalsInfo !== null && approvalsInfo !== 'error') scored.push(approvalsOk);
  const doneCount = scored.filter(Boolean).length;

  const item = (
    ok: boolean | null,
    title: string,
    detail: React.ReactNode,
    action?: React.ReactNode,
  ) => (
    <div className="security-item">
      <span className={`security-check ${ok === true ? 'ok' : ok === false ? 'warn' : 'na'}`}
        aria-hidden="true">
        {ok === true ? '✓' : ok === false ? '!' : '–'}
      </span>
      <div className="security-item-main">
        <strong>{title}</strong>
        <div className="muted small-text">{detail}</div>
        {action ? <div className="btn-row">{action}</div> : null}
      </div>
    </div>
  );

  return (
    <div className="card" id="pusat-keamanan">
      <h2>Pusat Keamanan</h2>
      <p className="muted small-text">
        Checklist dari status aplikasi saat ini ({doneCount}/{scored.length} terpenuhi).
        Item edukasi dicentang manual dan hanya tersimpan lokal di perangkat ini —
        centang bukan bukti ke server mana pun.
      </p>
      {error ? <p className="error">{error}</p> : null}
      {msg ? <p className="ok-text">{msg}</p> : null}

      {item(
        autoLockOk,
        'Auto-lock wallet',
        autoLockOk
          ? `Aktif: wallet terkunci setelah ${autoLockMinutes} menit tanpa aktivitas.`
          : 'Nonaktif. Wallet yang terbuka bisa dipakai siapa pun yang memegang HP-mu.',
        autoLockOk ? (
          <button type="button" className="btn small ghost"
            onClick={() => scrollToId('keamanan-dasar')}>
            Ubah Auto-lock
          </button>
        ) : (
          <button type="button" className="btn small primary" disabled={busy === 'autolock'}
            onClick={async () => {
              setBusy('autolock'); setError('');
              try {
                await onEnableAutoLock();
                setMsg('Auto-lock diaktifkan: 5 menit.');
              } catch (e) {
                setError(errText(e));
              } finally {
                setBusy('');
              }
            }}>
            {busy === 'autolock' ? 'Mengaktifkan…' : 'Aktifkan Auto-lock 5 Menit'}
          </button>
        ),
      )}

      {item(
        biometric === null ? null : biometric.available ? biometricOk : null,
        'Unlock biometrik',
        biometric === null
          ? 'Memeriksa ketersediaan biometrik…'
          : !biometric.available
            ? 'Tidak tersedia di perangkat ini. Kata sandi vault yang kuat tetap wajib.'
            : biometric.enabled
              ? 'Aktif di perangkat ini. Kata sandi tetap diperlukan untuk tanda tangan.'
              : 'Tersedia tapi belum aktif. Aktifkan agar membuka wallet tidak selalu mengetik kata sandi di tempat umum.',
        biometric?.available && !biometric.enabled ? (
          <button type="button" className="btn small ghost"
            onClick={() => scrollToId('keamanan-dasar')}>
            Aktifkan Biometrik
          </button>
        ) : undefined,
      )}

      {item(
        wcOk,
        'Sesi WalletConnect (dApp)',
        wcOk
          ? 'Tidak ada sesi dApp aktif.'
          : `${wcSessions.length} sesi aktif: ${wcSessions.map((x) => x.peerName).join(', ')}. Sesi aktif bisa meminta tanda tangan kapan pun.`,
        wcOk ? (
          <button type="button" className="btn small ghost"
            onClick={() => scrollToId('walletconnect')}>
            Lihat WalletConnect
          </button>
        ) : (
          <>
            <button type="button" className="btn small danger" disabled={busy === 'dc-all'}
              onClick={() => void disconnectAll()}>
              {busy === 'dc-all' ? 'Memutuskan…' : 'Putuskan Semua Sesi'}
            </button>
            <button type="button" className="btn small ghost"
              onClick={() => scrollToId('walletconnect')}>
              Daftar Sesi
            </button>
          </>
        ),
      )}

      {item(
        approvalsInfo === null || approvalsInfo === 'error' ? null : approvalsOk,
        'Approval token (izin spender)',
        approvalsInfo === null
          ? 'Memeriksa approval tercatat/router dikenal…'
          : approvalsInfo === 'error'
            ? 'Approval belum terbaca dari jaringan. Buka Approval Manager untuk memeriksa ulang.'
            : approvalsInfo.total === 0
              ? 'Tidak ada approval tercatat/router dikenal yang aktif.'
              : `${approvalsInfo.total} approval aktif, ${approvalsInfo.unlimited} di antaranya UNLIMITED. Cabut yang tidak lagi dipakai — approval unlimited adalah jalan drain paling umum.`,
        <button type="button" className="btn small ghost" onClick={onOpenApprovals}>
          Buka Approval Manager
        </button>,
      )}

      <div className="security-item">
        <span className={`security-check ${checks.backup ? 'ok' : 'warn'}`} aria-hidden="true">
          {checks.backup ? '✓' : '!'}
        </span>
        <div className="security-item-main">
          <strong>Backup terenkripsi</strong>
          <div className="muted small-text">
            Ekspor backup terenkripsi dan simpan file + kata sandi backup di
            tempat terpisah. Tanpa backup/frasa, HP hilang berarti aset hilang.
          </div>
          <label className="check-row">
            <input type="checkbox" checked={checks.backup}
              onChange={(e) => setCheck('backup', e.target.checked)} />
            <span>Saya sudah ekspor backup dan menyimpannya terpisah dari kata sandinya.</span>
          </label>
          <div className="btn-row">
            <button type="button" className="btn small ghost"
              onClick={() => scrollToId('backup-terenkripsi')}>
              Ke Ekspor Backup
            </button>
          </div>
        </div>
      </div>

      <div className="security-item">
        <span className={`security-check ${checks.phraseOffline ? 'ok' : 'warn'}`} aria-hidden="true">
          {checks.phraseOffline ? '✓' : '!'}
        </span>
        <div className="security-item-main">
          <strong>Frasa pemulihan offline</strong>
          <div className="muted small-text">
            Frasa hanya ditulis di kertas/media offline. Jangan foto, jangan
            simpan di cloud/chat/catatan HP, dan jangan pernah ketik frasa di
            situs/dApp mana pun — dApp sah tidak pernah memintanya.
          </div>
          <label className="check-row">
            <input type="checkbox" checked={checks.phraseOffline}
              onChange={(e) => setCheck('phraseOffline', e.target.checked)} />
            <span>Frasa saya tersimpan offline dan tidak pernah saya ketik di situs mana pun.</span>
          </label>
        </div>
      </div>

      <div className="security-item">
        <span className={`security-check ${checks.separateWallets ? 'ok' : 'warn'}`} aria-hidden="true">
          {checks.separateWallets ? '✓' : '!'}
        </span>
        <div className="security-item-main">
          <strong>Wallet dApp terpisah dari wallet simpan</strong>
          <div className="muted small-text">
            Pakai satu wallet kecil khusus dApp/swap dan wallet lain untuk
            simpanan yang tidak pernah terhubung ke dApp. Bila wallet dApp kena
            drain, simpanan utama tetap aman.
          </div>
          <label className="check-row">
            <input type="checkbox" checked={checks.separateWallets}
              onChange={(e) => setCheck('separateWallets', e.target.checked)} />
            <span>Saya memakai wallet terpisah untuk dApp dan simpanan.</span>
          </label>
          <div className="btn-row">
            <button type="button" className="btn small ghost"
              onClick={() => scrollToId('kelola-wallet')}>
              Kelola Wallet
            </button>
          </div>
        </div>
      </div>

      <h3 className="subhead">Anti-Malware HP</h3>
      <p className="muted small-text">
        Banyak kasus drain berawal dari malware di HP korban (aplikasi palsu,
        izin Accessibility, overlay layar login palsu, clipboard diganti).
        Aplikasi ini <strong>tidak bisa mendeteksi malware secara pasti</strong> —
        checklist ini edukasi pencegahan yang kamu centang sendiri setelah
        memeriksanya di pengaturan Android.
      </p>
      <div className="security-item">
        <span className="security-check ok" aria-hidden="true">✓</span>
        <div className="security-item-main">
          <strong>Anti-screenshot/overlay aplikasi ini: AKTIF</strong>
          <div className="muted small-text">
            NEXORA Wallet memakai FLAG_SECURE: screenshot, rekam layar, dan
            thumbnail aplikasi terakhir diblokir sistem, sehingga overlay/
            perekam tidak bisa mengintip layar wallet semudah aplikasi biasa.
            Ini perlindungan sebagian — malware dengan izin Accessibility tetap
            berbahaya, jadi item di bawah tetap penting.
          </div>
        </div>
      </div>
      {([
        ['installResmi', 'Hanya install dari sumber resmi',
          'Install aplikasi wallet hanya dari sumber resmi/pengembangnya. Untuk APK langsung, verifikasi nama paket dan tanda tangan (signature) sama dengan rilis resmi sebelum memasang; APK dari grup chat/tautan acak adalah jalur malware paling umum.'],
        ['playProtect', 'Play Protect aktif',
          'Pastikan Google Play Protect menyala (Play Store → profil → Play Protect) dan tidak ada peringatan aplikasi berbahaya yang diabaikan.'],
        ['noAccessibility', 'Tidak memberi izin Accessibility ke aplikasi tak dikenal',
          'Izin Accessibility bisa membaca layar, menekan tombol, dan mengisi formulir atas namamu. Hanya beri ke aplikasi yang benar-benar kamu kenal dan butuhkan; cabut dari aplikasi lain di Pengaturan Android → Aksesibilitas.'],
        ['overlayClipboard', 'Waspada overlay palsu & clipboard hijacking',
          'Layar login/frasa yang tiba-tiba muncul di atas aplikasi lain bisa overlay palsu. Clipboard juga bisa diganti malware: setelah menempel alamat tujuan, selalu periksa ulang alamat lengkapnya sebelum pratinjau — jangan hanya cek awal/akhir.'],
        ['phraseNoCloud', 'Frasa tidak disimpan di galeri/catatan/cloud',
          'Jangan foto frasa, jangan simpan di galeri, aplikasi catatan, chat, email, atau cloud. Malware dan akun cloud yang bocor membaca semuanya. Kertas offline tetap yang teraman.'],
        ['androidUpdate', 'Android & aplikasi terupdate',
          'Pasang update keamanan Android dan aplikasi resmi secara berkala; celah lama adalah pintu malware.'],
        ['bigWalletSeparateDevice', 'Wallet simpan besar terpisah dari HP harian',
          'Simpanan besar sebaiknya di wallet yang jarang dibuka dan tidak dipakai dApp di HP harian yang penuh aplikasi. HP harian cukup memegang wallet kecil untuk transaksi.'],
      ] as [keyof SecurityLocalChecks, string, string][]).map(([key, title, detail]) => (
        <div className="security-item" key={key}>
          <span className={`security-check ${checks[key] ? 'ok' : 'warn'}`} aria-hidden="true">
            {checks[key] ? '✓' : '!'}
          </span>
          <div className="security-item-main">
            <strong>{title}</strong>
            <div className="muted small-text">{detail}</div>
            <label className="check-row">
              <input type="checkbox" checked={checks[key]}
                onChange={(e) => setCheck(key, e.target.checked)} />
              <span>Sudah saya periksa/lakukan di HP ini.</span>
            </label>
          </div>
        </div>
      ))}
      <div className="emergency-guide">
        <strong>Curiga HP terinfeksi malware?</strong>
        <ol className="plain-list">
          <li>
            <strong>Jangan buka wallet dan jangan ketik frasa/kata sandi di HP itu.</strong>{' '}
            Malware bisa merekam ketikan dan layar.
          </li>
          <li>
            <strong>Pindahkan dana dari perangkat bersih</strong> memakai frasa
            pemulihan: buat/impor wallet di perangkat tepercaya, lalu kirim aset
            ke wallet baru berfrasa baru. Anggap frasa lama bocor.
          </li>
          <li>
            Setelah dana aman, <strong>reset pabrik HP yang dicurigai</strong>,
            pasang ulang hanya aplikasi resmi, dan jangan pulihkan APK dari
            backup lama.
          </li>
          <li>
            Ganti kata sandi email/akun penting dari perangkat bersih dan
            aktifkan verifikasi dua langkah.
          </li>
        </ol>
      </div>

      <h3 className="subhead">Panduan Darurat</h3>
      <button type="button" className="btn danger block"
        aria-expanded={showEmergency}
        onClick={() => setShowEmergency((v) => !v)}>
        <Icon d={ICONS.alert} />
        {showEmergency ? 'Tutup Panduan' : 'Wallet Terindikasi Bocor — Apa yang Harus Dilakukan?'}
      </button>
      {showEmergency ? (
        <div className="emergency-guide">
          <ol className="plain-list">
            <li>
              <strong>Jangan panik dan jangan percaya “tim recovery”.</strong>{' '}
              Siapa pun yang meminta frasa pemulihan/kunci privat untuk
              “menyelamatkan” aset adalah penipu. Jangan klik tautan pemulihan
              dari DM/komentar.
            </li>
            <li>
              <strong>Buat wallet BARU di perangkat yang bersih</strong> (HP lain
              yang tepercaya bila ada, atau aplikasi resmi yang baru dipasang),
              dengan frasa pemulihan baru yang ditulis offline. Jangan pakai
              frasa lama lagi — anggap bocor permanen.
            </li>
            <li>
              <strong>Pindahkan aset tersisa ke wallet baru secepatnya</strong>,
              mulai dari nilai terbesar. Bila perlu fee native di wallet lama,
              kirim secukupnya dan langsung pindahkan tokennya dalam satu
              rangkaian — bot penyapu (sweeper) bisa mengambil fee/aset yang
              baru masuk ke wallet bocor, jadi jangan biarkan saldo mengendap di sana.
            </li>
            <li>
              <strong>Putuskan semua sesi WalletConnect</strong> dan{' '}
              <strong>cabut approval</strong> di Approval Manager untuk wallet
              lama, terutama yang UNLIMITED dan dari dApp tak dikenal.
            </li>
            <li>
              <strong>Berhenti memakai wallet lama.</strong> Alamat lama tetap
              bisa menerima kiriman, tetapi apa pun yang masuk bisa disapu.
              Beri tahu pengirim rutinmu alamat baru lewat jalur yang aman.
            </li>
            <li>
              <strong>Kenali sumber bocornya.</strong> Approval EVM yang jahat
              hanya bisa memindahkan token EVM yang di-approve — ia{' '}
              <strong>tidak bisa memindahkan BTC</strong> (atau LTC/SOL/TRX
              native). Bila BTC ikut hilang bersamaan dengan aset lain, itu
              indikasi kuat frasa pemulihan/kunci privat bocor (pernah diketik
              di situs palsu, difoto, atau perangkat terinfeksi), bukan sekadar
              approval jahat. Ganti kata sandi penting lain dari perangkat bersih.
            </li>
          </ol>
          <div className="btn-row">
            {wcSessions.length > 0 ? (
              <button type="button" className="btn small danger" disabled={busy === 'dc-all'}
                onClick={() => void disconnectAll()}>
                {busy === 'dc-all' ? 'Memutuskan…' : 'Putuskan Semua Sesi WC'}
              </button>
            ) : null}
            <button type="button" className="btn small ghost" onClick={onOpenApprovals}>
              Cabut Approval
            </button>
            <button type="button" className="btn small ghost"
              onClick={() => scrollToId('kelola-wallet')}>
              Buat Wallet Baru
            </button>
          </div>
        </div>
      ) : null}
    </div>
  );
}

function Settings({
  settings,
  relayUrl,
  autoLockMinutes,
  onSettingsChange,
  onTestnetsChanged,
  onLock,
  wallets,
  activeWalletId,
  onSwitchWallet,
  onWalletChanged,
  onBackupImported,
  onOpenApprovals,
  wcProjectId,
  wcStatus,
  wcError,
  wcSessions,
  onSaveWcProjectId,
  onWcPair,
  onWcDisconnect,
}: {
  settings: WalletSettings | null;
  relayUrl: string;
  autoLockMinutes: number;
  onSettingsChange: (patch: Partial<WalletSettings>) => void;
  onTestnetsChanged: () => Promise<void>;
  onLock: () => void;
  wallets: WalletInfo[];
  activeWalletId: string | number | null;
  onSwitchWallet: (wallet: WalletInfo, password: string) => Promise<void>;
  onWalletChanged: () => Promise<void>;
  onBackupImported: () => Promise<void>;
  onOpenApprovals: () => void;
  wcProjectId: string;
  wcStatus: WcStatus;
  wcError: string;
  wcSessions: WcSessionInfo[];
  onSaveWcProjectId: (id: string) => Promise<void>;
  onWcPair: (uri: string) => Promise<void>;
  onWcDisconnect: (topic: string) => Promise<void>;
}) {
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');
  const [msg, setMsg] = useState('');
  const [rpcDrafts, setRpcDrafts] = useState<Record<string, string>>(
    () => ({ ...(settings?.rpc_urls ?? {}) }),
  );
  const [biometric, setBiometric] = useState<BiometricStatus | null>(null);
  const [bioPassword, setBioPassword] = useState('');
  const [trongridDraft, setTrongridDraft] = useState('');
  const [trongridMsg, setTrongridMsg] = useState('');
  const [trongridError, setTrongridError] = useState('');
  const [pimlicoDraft, setPimlicoDraft] = useState('');
  const [pimlicoMsg, setPimlicoMsg] = useState('');
  const [pimlicoError, setPimlicoError] = useState('');
  const [gaslessStatus, setGaslessStatus] = useState<GaslessStatus | null>(null);
  const [revokePassword, setRevokePassword] = useState('');
  const [revokeMsg, setRevokeMsg] = useState('');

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

  const refreshGaslessStatus = async () => {
    try {
      setGaslessStatus(await bridge.gaslessStatus());
    } catch {
      setGaslessStatus(null);
    }
  };

  useEffect(() => {
    void refreshGaslessStatus();
    // eslint-disable-next-line react-hooks/exhaustive-deps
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

  const trongridKeySaved =
    ((settings as (WalletSettings & { trongrid_api_key?: string }) | null)
      ?.trongrid_api_key ?? '').trim().length > 0;

  const saveTrongridKey = async (apiKey: string) => {
    setBusy(apiKey ? 'trongrid-save' : 'trongrid-clear');
    setTrongridError(''); setTrongridMsg('');
    try {
      const setKey = (bridge as unknown as {
        setTrongridApiKey?: (key: string) => Promise<unknown>;
      }).setTrongridApiKey;
      if (typeof setKey !== 'function') {
        throw new Error(
          'Penyimpanan TronGrid API Key belum tersedia di build ini. Perbarui aplikasi; saldo TRC-20 tetap memakai batas publik TronGrid.',
        );
      }
      await setKey(apiKey);
      setTrongridDraft('');
      onSettingsChange(
        { trongrid_api_key: apiKey } as Partial<WalletSettings>,
      );
      setTrongridMsg(
        apiKey
          ? 'TronGrid API Key tersimpan lokal di perangkat ini. Refresh token TRC-20 untuk memakainya.'
          : 'TronGrid API Key dihapus. Aplikasi kembali memakai batas publik TronGrid.',
      );
    } catch (e) {
      setTrongridError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const pimlicoKeySaved = gaslessStatus?.configured ??
    settings?.pimlico_api_key_configured ?? false;

  const savePimlicoKey = async (apiKey: string) => {
    setBusy(apiKey ? 'pimlico-save' : 'pimlico-clear');
    setPimlicoError(''); setPimlicoMsg('');
    try {
      await bridge.setPimlicoApiKey(apiKey);
      setPimlicoDraft('');
      onSettingsChange({ pimlico_api_key_configured: !!apiKey });
      await refreshGaslessStatus();
      setPimlicoMsg(
        apiKey
          ? 'API key Pimlico tersimpan lokal. Gasless USDT kini bisa dipilih di Kirim Aset.'
          : 'API key Pimlico dihapus. Gasless nonaktif; kirim biasa tetap jalan.',
      );
    } catch (e) {
      setPimlicoError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const revokeDelegation = async (networkId: string, networkName: string) => {
    setBusy(`revoke-delegation-${networkId}`);
    setPimlicoError(''); setRevokeMsg('');
    try {
      const res = await bridge.gaslessRevokeDelegation(networkId, revokePassword);
      setRevokePassword('');
      setRevokeMsg(
        `Pencabutan delegasi ${networkName} terkirim (tx ${res.tx_hash}). ` +
        'Tunggu konfirmasi jaringan, lalu periksa status delegasi lagi.',
      );
      window.setTimeout(() => void refreshGaslessStatus(), 15000);
    } catch (e) {
      setPimlicoError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const rpcEntries = Object.entries(settings?.rpc_urls ?? {});

  return (
    <>
      <div className="card" id="keamanan-dasar">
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

      <SecurityCenter
        autoLockMinutes={autoLockMinutes}
        biometric={biometric}
        wcSessions={wcSessions}
        onDisconnectWc={onWcDisconnect}
        onOpenApprovals={onOpenApprovals}
        onEnableAutoLock={() => saveAutoLock(5)}
      />

      <WalletManager
        wallets={wallets}
        activeWalletId={activeWalletId}
        onSwitch={onSwitchWallet}
        onChanged={onWalletChanged}
        renderAddWallet={(onDone) => <Onboarding onDone={onDone} />}
      />

      <NotificationsSection
        settings={settings}
        relayUrl={relayUrl}
        onSettingsChange={onSettingsChange}
      />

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

        <h3 className="subhead">TronGrid API Key (Opsional)</h3>
        <div className="status-line">
          <span className={trongridKeySaved ? 'dot ok' : 'dot off'} />
          <span>
            {trongridKeySaved
              ? 'API key terisi dan tersimpan lokal di perangkat ini.'
              : 'Belum diisi — memakai batas publik TronGrid (bisa kena batas 429 saat ramai).'}
          </span>
        </div>
        <p className="muted small-text">
          API key gratis dari{' '}
          <a className="explorer-link" href="https://www.trongrid.io/"
            target="_blank" rel="noreferrer">
            trongrid.io <Icon d={ICONS.external} />
          </a>{' '}
          menaikkan batas permintaan saat membaca saldo TRX/TRC-20, jadi error
          “server sibuk/429” jauh lebih jarang. Key hanya tersimpan lokal di
          perangkat ini, tidak ikut backup terenkripsi, dan tidak pernah
          ditampilkan kembali. Jangan bagikan key ini ke siapa pun.
        </p>
        <label className="field">
          <span>TronGrid API Key</span>
          <input type="password" autoComplete="off" autoCapitalize="none"
            autoCorrect="off" spellCheck={false}
            value={trongridDraft}
            onChange={(e) => setTrongridDraft(e.target.value)}
            placeholder={trongridKeySaved
              ? 'Sudah terisi — isi untuk mengganti'
              : 'Tempel API key dari trongrid.io'} />
        </label>
        {trongridError ? <p className="error">{trongridError}</p> : null}
        {trongridMsg ? <p className="ok-text">{trongridMsg}</p> : null}
        <div className="btn-row">
          <button type="button" className="btn primary"
            disabled={!!busy || !trongridDraft.trim()}
            onClick={() => void saveTrongridKey(trongridDraft.trim())}>
            {busy === 'trongrid-save' ? 'Menyimpan…' : 'Simpan API Key'}
          </button>
          {trongridKeySaved ? (
            <button type="button" className="btn danger-ghost" disabled={!!busy}
              onClick={() => void saveTrongridKey('')}>
              {busy === 'trongrid-clear' ? 'Menghapus…' : 'Hapus API Key'}
            </button>
          ) : null}
        </div>
        <h3 className="subhead">Gasless Pimlico (Kirim USDT Tanpa Koin Native)</h3>
        <div className="status-line">
          <span className={pimlicoKeySaved ? 'dot ok' : 'dot off'} />
          <span>
            {pimlicoKeySaved
              ? 'API key Pimlico terisi. Gasless USDT aktif di Kirim Aset.'
              : 'Belum aktif — isi API key Pimlico untuk mengaktifkan gasless USDT.'}
          </span>
        </div>
        <p className="muted small-text">
          Gasless membuat kamu bisa mengirim USDT di BNB Smart Chain, Ethereum,
          dan Polygon tanpa BNB/ETH/POL: Pimlico membayar gas native dan memotong
          ongkosnya langsung dari USDT yang sama (markup Pimlico 10% sudah termasuk
          di quote). Aplikasi tidak menalangi gas dan tidak ada deposit gas dari kami.
        </p>
        <p className="muted small-text">
          Cara membuat API key: buka{' '}
          <a className="explorer-link" href="https://dashboard.pimlico.io/"
            target="_blank" rel="noreferrer">
            dashboard.pimlico.io <Icon d={ICONS.external} />
          </a>
          , buat akun, buat API key, lalu tempel di bawah. Jujur soal plan: plan
          gratis Pimlico hanya untuk testnet dan tidak mencakup ERC-20 Paymaster;
          mainnet membutuhkan plan pay-as-you-go dengan kartu terdaftar di dashboard
          Pimlico (tanpa biaya bulanan, hanya markup 10% per transaksi). Key hanya
          tersimpan lokal di perangkat ini, tidak ikut backup terenkripsi, tidak
          pernah ditampilkan kembali, dan hanya dikirim ke Pimlico. Jangan bagikan
          key ini ke siapa pun.
        </p>
        <label className="field">
          <span>API Key Pimlico</span>
          <input type="password" autoComplete="off" autoCapitalize="none"
            autoCorrect="off" spellCheck={false}
            value={pimlicoDraft}
            onChange={(e) => setPimlicoDraft(e.target.value)}
            placeholder={pimlicoKeySaved
              ? 'Sudah terisi — isi untuk mengganti'
              : 'Tempel API key dari dashboard.pimlico.io'} />
        </label>
        {pimlicoError ? <p className="error">{pimlicoError}</p> : null}
        {pimlicoMsg ? <p className="ok-text">{pimlicoMsg}</p> : null}
        <div className="btn-row">
          <button type="button" className="btn primary"
            disabled={!!busy || !pimlicoDraft.trim()}
            onClick={() => void savePimlicoKey(pimlicoDraft.trim())}>
            {busy === 'pimlico-save' ? 'Menyimpan…' : 'Simpan API Key Pimlico'}
          </button>
          {pimlicoKeySaved ? (
            <button type="button" className="btn danger-ghost" disabled={!!busy}
              onClick={() => void savePimlicoKey('')}>
              {busy === 'pimlico-clear' ? 'Menghapus…' : 'Hapus API Key Pimlico'}
            </button>
          ) : null}
        </div>

        <h3 className="subhead">Status Delegasi EIP-7702</h3>
        <p className="muted small-text">
          Gasless pertama di tiap jaringan mendelegasikan alamatmu (alamat tetap
          sama) ke Simple7702Account
          {gaslessStatus ? <> (<span className="mono break">{gaslessStatus.implementation}</span>)</> : null}.
          Delegasi asing yang tidak dikenal diblokir Signing Guard. Mencabut
          delegasi butuh sedikit koin native untuk gas.
        </p>
        {gaslessStatus ? (
          gaslessStatus.chains.map((chain) => (
            <div key={chain.network_id}>
              <KvRow label={chain.network_name}>
                {chain.delegation === 'none'
                  ? 'Belum terdelegasi'
                  : chain.delegation === 'known'
                    ? 'Terdelegasi ke Simple7702Account (dikenal)'
                    : chain.delegation === 'unknown'
                      ? `TERDELEGASI KE ALAMAT ASING: ${chain.delegation_detail ?? ''}`
                      : `Tidak terbaca: ${chain.delegation_detail ?? 'RPC gagal'}`}
              </KvRow>
              {chain.delegation === 'known' || chain.delegation === 'unknown' ? (
                <button type="button" className="btn small danger-ghost"
                  disabled={!!busy || !revokePassword}
                  onClick={() => void revokeDelegation(chain.network_id, chain.network_name)}>
                  {busy === `revoke-delegation-${chain.network_id}`
                    ? 'Mencabut…'
                    : `Cabut Delegasi ${chain.network_name}`}
                </button>
              ) : null}
            </div>
          ))
        ) : (
          <p className="muted small-text">Status delegasi belum terbaca dari jaringan.</p>
        )}
        <label className="field">
          <span>Kata sandi vault untuk mencabut delegasi</span>
          <input type="password" autoComplete="current-password" value={revokePassword}
            onChange={(e) => setRevokePassword(e.target.value)} />
        </label>
        {revokeMsg ? <p className="ok-text">{revokeMsg}</p> : null}
        <button type="button" className="btn small ghost" disabled={!!busy}
          onClick={() => void refreshGaslessStatus()}>
          Periksa Ulang Status Delegasi
        </button>
      </div>

      <ContactsSection />

      <BackupSection onImported={onBackupImported} />

      <WalletConnectSection
        projectId={wcProjectId}
        onSaveProjectId={onSaveWcProjectId}
        status={wcStatus}
        statusError={wcError}
        sessions={wcSessions}
        onPair={onWcPair}
        onDisconnect={onWcDisconnect}
      />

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
          swap dengan konfirmasi manual, multi-wallet, buku alamat anti-poisoning,
          approval manager, token SPL/TRC-20, backup terenkripsi, WalletConnect,
          token kustom dengan metadata dan inspector on-chain, serta AI Assistant
          read-only lewat relay MCP. Kunci privat dan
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
