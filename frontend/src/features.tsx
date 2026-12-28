// Fitur UI v1.1.0: buku alamat, approval manager, token SPL/TRC-20,
// multi-wallet, notifikasi+background, backup, WalletConnect.
// Semua aksi tanda tangan tetap manual + kata sandi; tidak ada auto-sign.
import { useCallback, useEffect, useState } from 'react';
import QRCode from 'qrcode';
import {
  bridge,
  type Address,
  type Approval,
  type BackupPreview,
  type Contact,
  type GenericPreview,
  type SendResult,
  type SplToken,
  type Trc20Token,
  type WalletInfo,
  type WalletSettings,
} from './bridge';
import {
  CopyButton, EVM_NETWORKS, GenericPreviewView, ICONS, Icon, KvRow,
  SigningGuardPanel, Warning,
  errText, fmtDate, networkLabel, notifyUser, sanitizeErrorText, shortAddr,
  txStatusLabel, watchTxStatus,
} from './ui';
import {
  analyzeCalldata, analyzePersonalSign, analyzeTypedData, guardAcksSatisfied,
  mergeGuard, normalizeBackendGuard,
} from './guard';
import { DEFAULT_WC_PROJECT_ID, parseWcUri, chainLabel, caipChainToNetwork, decodeSignMessage, personalSignParts, summarizeWcTransaction } from './wc';
import type { WcProposal, WcRequest, WcSessionInfo } from './walletconnect';

export const CONTACT_NETWORKS = [
  'bitcoin', 'litecoin', 'ethereum', 'bnb', 'polygon', 'solana', 'tron',
];

export function contactName(c: Contact | string | null | undefined): string {
  if (!c) return '';
  return typeof c === 'string' ? c : c.name;
}

/* ---------------- Buku Alamat ---------------- */

export function ContactsSection() {
  const [contacts, setContacts] = useState<Contact[]>([]);
  const [loading, setLoading] = useState(true);
  const [editing, setEditing] = useState<Contact | null>(null);
  const [showForm, setShowForm] = useState(false);
  const [name, setName] = useState('');
  const [address, setAddress] = useState('');
  const [network, setNetwork] = useState('ethereum');
  const [note, setNote] = useState('');
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');
  const [msg, setMsg] = useState('');

  const refresh = useCallback(async () => {
    try {
      const res = await bridge.listContacts();
      setContacts(res.contacts);
    } catch (e) {
      setError(errText(e));
    } finally {
      setLoading(false);
    }
  }, []);
  useEffect(() => { void refresh(); }, [refresh]);

  const openAdd = () => {
    setEditing(null); setName(''); setAddress(''); setNetwork('ethereum'); setNote('');
    setShowForm(true); setError(''); setMsg('');
  };
  const openEdit = (c: Contact) => {
    setEditing(c); setName(c.name); setAddress(c.address); setNetwork(c.network);
    setNote(c.note ?? ''); setShowForm(true); setError(''); setMsg('');
  };

  const save = async () => {
    setBusy('save'); setError(''); setMsg('');
    try {
      const args = { name: name.trim(), address: address.trim(), network, note: note.trim() };
      if (editing) await bridge.updateContact({ id: editing.id, ...args });
      else await bridge.addContact(args);
      setShowForm(false);
      setMsg(editing ? 'Kontak diperbarui.' : 'Kontak tersimpan di buku alamat.');
      await refresh();
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const remove = async (c: Contact) => {
    setBusy(`del-${c.id}`); setError(''); setMsg('');
    try {
      await bridge.deleteContact(c.id);
      setContacts((prev) => prev.filter((x) => x.id !== c.id));
      setMsg(`Kontak "${c.name}" dihapus.`);
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  return (
    <div className="card">
      <h2>Buku Alamat</h2>
      <p className="muted small-text">
        Simpan alamat yang sering kamu kirimi. Kontak tersimpan membantu
        mendeteksi alamat poisoning (alamat palsu yang mirip kontak aslimu)
        sebelum kamu mengirim.
      </p>
      {error ? <p className="error">{error}</p> : null}
      {msg ? <p className="ok-text">{msg}</p> : null}
      {loading ? (
        <p className="muted">Memuat kontak…</p>
      ) : contacts.length === 0 ? (
        <p className="muted">Belum ada kontak tersimpan.</p>
      ) : (
        contacts.map((c) => (
          <div className="row-item" key={String(c.id)}>
            <div className="row-main">
              <div className="row-title">
                {c.name}
                <span className="muted"> · {networkLabel(c.network)}</span>
              </div>
              <div className="mono break small-text">{c.address}</div>
              {c.note ? <div className="muted small-text">{c.note}</div> : null}
              <div className="btn-row">
                <CopyButton text={c.address} label={`Salin alamat ${c.name}`} />
                <button type="button" className="btn small ghost" disabled={!!busy}
                  onClick={() => openEdit(c)}>
                  <Icon d={ICONS.edit} /> Edit
                </button>
                <button type="button" className="btn small danger-ghost"
                  disabled={!!busy} onClick={() => void remove(c)}>
                  {busy === `del-${c.id}` ? 'Menghapus…' : 'Hapus'}
                </button>
              </div>
            </div>
          </div>
        ))
      )}
      {!showForm ? (
        <button type="button" className="btn primary block" onClick={openAdd}>
          <Icon d={ICONS.plus} /> Tambah Kontak
        </button>
      ) : (
        <div className="inspect-box">
          <h3 className="subhead">{editing ? 'Edit Kontak' : 'Kontak Baru'}</h3>
          <label className="field">
            <span>Nama kontak</span>
            <input type="text" value={name} onChange={(e) => setName(e.target.value)}
              placeholder="mis. Dompet utama saya" />
          </label>
          <label className="field">
            <span>Jaringan</span>
            <select value={network} onChange={(e) => setNetwork(e.target.value)}>
              {CONTACT_NETWORKS.map((n) => (
                <option key={n} value={n}>{networkLabel(n)}</option>
              ))}
            </select>
          </label>
          <label className="field">
            <span>Alamat</span>
            <input type="text" autoCapitalize="none" autoCorrect="off" spellCheck={false}
              value={address} onChange={(e) => setAddress(e.target.value)}
              placeholder="Alamat lengkap, periksa tiap karakter" />
          </label>
          <label className="field">
            <span>Catatan (opsional)</span>
            <input type="text" value={note} onChange={(e) => setNote(e.target.value)} />
          </label>
          <div className="btn-row">
            <button type="button" className="btn primary"
              disabled={!!busy || !name.trim() || !address.trim()}
              onClick={() => void save()}>
              {busy === 'save' ? 'Menyimpan…' : 'Simpan Kontak'}
            </button>
            <button type="button" className="btn ghost" disabled={!!busy}
              onClick={() => setShowForm(false)}>
              Batal
            </button>
          </div>
        </div>
      )}
    </div>
  );
}

/* ---------------- Approval Manager ---------------- */

function ApprovalRow({
  approval,
  onRevoke,
}: {
  approval: Approval;
  onRevoke: (a: Approval) => void;
}) {
  return (
    <div className="row-item">
      <div className="row-main">
        <div className="row-title">
          {approval.token_symbol || 'Token'}
          <span className="muted"> · {approval.network_name || networkLabel(approval.network_id)}</span>
          {approval.unlimited ? <span className="chip danger approval-chip">UNLIMITED</span> : null}
        </div>
        <div className="small-text">
          Izin: {approval.unlimited ? 'tidak terbatas' : approval.allowance_display}
        </div>
        <div className="small-text">
          Spender: {approval.spender_label || 'Tidak dikenal'}
          {/dapp|walletconnect/i.test(`${approval.spender_label} ${approval.source}`) ? (
            <span className="chip warn approval-chip">
              Dari dApp{approval.spender_label ? `: ${approval.spender_label}` : ''}
            </span>
          ) : null}
        </div>
        <div className="mono break small-text">{approval.spender}</div>
        <div className="muted small-text">
          Token: <span className="mono">{shortAddr(approval.token, 10, 8)}</span> · Sumber:{' '}
          {approval.source === 'recorded' || /catat|record/i.test(approval.source)
            ? 'tercatat aplikasi'
            : /router|known|dikenal/i.test(approval.source)
              ? 'router dikenal'
              : approval.source}
        </div>
        {approval.error ? (
          <div className="error small-text">{sanitizeErrorText(approval.error)}</div>
        ) : null}
      </div>
      <div className="row-side">
        <button type="button" className="btn small danger-ghost"
          disabled={!!approval.error && !approval.allowance_raw}
          onClick={() => onRevoke(approval)}>
          Cabut
        </button>
      </div>
    </div>
  );
}

export function ApprovalsSection({ onExecuted }: { onExecuted: () => void }) {
  const [approvals, setApprovals] = useState<Approval[] | null>(null);
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');
  const [msg, setMsg] = useState('');
  // Cek manual
  const [network, setNetwork] = useState('ethereum');
  const [token, setToken] = useState('');
  const [spender, setSpender] = useState('');
  const [checked, setChecked] = useState<Approval | null>(null);
  // Cabut
  const [revoking, setRevoking] = useState<Approval | null>(null);
  const [preview, setPreview] = useState<GenericPreview | null>(null);
  const [password, setPassword] = useState('');
  const [confirmed, setConfirmed] = useState(false);
  const [result, setResult] = useState<SendResult | null>(null);

  const refresh = useCallback(async () => {
    setBusy('list'); setError('');
    try {
      const res = await bridge.listApprovals();
      setApprovals(res.approvals);
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  }, []);
  useEffect(() => { void refresh(); }, [refresh]);

  const checkManual = async () => {
    setBusy('check'); setError(''); setChecked(null);
    try {
      const res = await bridge.checkApproval(network, token.trim(), spender.trim());
      setChecked(res.approval);
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const startRevoke = async (a: Approval) => {
    setRevoking(a); setPreview(null); setResult(null); setPassword('');
    setConfirmed(false); setError(''); setMsg('');
    setBusy('preview');
    try {
      setPreview(await bridge.revokePreview(a.network_id, a.token, a.spender));
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const executeRevoke = async () => {
    if (!revoking) return;
    setBusy('execute'); setError('');
    try {
      const res = await bridge.revokeExecute(
        revoking.network_id, revoking.token, revoking.spender, password,
      );
      setResult(res);
      setPassword('');
      notifyUser('Approval dicabut', `Pencabutan izin ${revoking.token_symbol} terkirim ke jaringan.`);
      watchTxStatus(res.tx_hash, 'Pencabutan approval');
      onExecuted();
      void refresh();
    } catch (e) {
      setError(errText(e));
      notifyUser('Pencabutan approval gagal', errText(e));
    } finally {
      setBusy('');
    }
  };

  return (
    <div className="card" id="approval-manager">
      <h2>Approval Token (Izin Spender)</h2>
      <p className="muted small-text">
        Daftar ini mencakup approval yang <strong>tercatat aplikasi</strong> dan{' '}
        <strong>router DEX dikenal</strong> — bukan semua approval on-chain yang
        pernah kamu berikan dari aplikasi lain. Approval UNLIMITED berarti
        spender bisa memindahkan token itu tanpa batas; cabut yang tidak lagi
        kamu pakai. Gunakan cek manual di bawah untuk pasangan token+spender lain.
      </p>
      {error ? <p className="error">{error}</p> : null}
      {msg ? <p className="ok-text">{msg}</p> : null}
      {approvals === null ? (
        <p className="muted">{busy === 'list' ? 'Memeriksa approval on-chain…' : 'Belum dimuat.'}</p>
      ) : approvals.length === 0 ? (
        <p className="muted">
          Tidak ada approval tercatat/router dikenal yang aktif untuk wallet ini.
        </p>
      ) : (
        approvals.map((a) => (
          <ApprovalRow key={String(a.id)} approval={a} onRevoke={(x) => void startRevoke(x)} />
        ))
      )}
      <button type="button" className="btn ghost block" disabled={busy === 'list'}
        onClick={() => void refresh()}>
        <Icon d={ICONS.refresh} />
        {busy === 'list' ? 'Memeriksa ulang…' : 'Periksa Ulang Approval'}
      </button>

      <h3 className="subhead">Cek Manual Token + Spender</h3>
      <label className="field">
        <span>Jaringan</span>
        <select value={network} onChange={(e) => { setNetwork(e.target.value); setChecked(null); }}>
          {EVM_NETWORKS.map((n) => (
            <option key={n.id} value={n.id}>{n.label}</option>
          ))}
        </select>
      </label>
      <label className="field">
        <span>Alamat contract token</span>
        <input type="text" autoCapitalize="none" autoCorrect="off" spellCheck={false}
          value={token} onChange={(e) => { setToken(e.target.value); setChecked(null); }}
          placeholder="0x…" />
      </label>
      <label className="field">
        <span>Alamat spender</span>
        <input type="text" autoCapitalize="none" autoCorrect="off" spellCheck={false}
          value={spender} onChange={(e) => { setSpender(e.target.value); setChecked(null); }}
          placeholder="0x…" />
      </label>
      <button type="button" className="btn ghost block"
        disabled={!!busy || !token.trim() || !spender.trim()}
        onClick={() => void checkManual()}>
        {busy === 'check' ? 'Memeriksa…' : 'Cek Approval Ini'}
      </button>
      {checked ? <ApprovalRow approval={checked} onRevoke={(x) => void startRevoke(x)} /> : null}

      {revoking ? (
        <div className="inspect-box">
          <h3 className="subhead">Cabut Approval {revoking.token_symbol}</h3>
          <KvRow label="Jaringan">{revoking.network_name || networkLabel(revoking.network_id)}</KvRow>
          <KvRow label="Token"><span className="mono break">{revoking.token}</span></KvRow>
          <KvRow label="Spender">
            <span className="mono break">{revoking.spender_label ? `${revoking.spender_label} · ` : ''}{revoking.spender}</span>
          </KvRow>
          <KvRow label="Izin saat ini">
            {revoking.unlimited ? 'UNLIMITED (tidak terbatas)' : revoking.allowance_display}
          </KvRow>
          {busy === 'preview' ? <p className="muted">Membuat pratinjau fee pencabutan…</p> : null}
          {preview ? (
            <>
              {preview.fee_display ? <KvRow label="Biaya jaringan (fee)">{preview.fee_display}</KvRow> : null}
              {preview.total_display ? <KvRow label="Total">{preview.total_display}</KvRow> : null}
              {(preview.warnings ?? []).map((w, i) => (
                <p className="warn-text" key={i}>{w}</p>
              ))}
              <p className="muted small-text">
                Pencabutan mengirim transaksi approve(0) ke contract token. Setelah
                terkonfirmasi, spender tidak bisa lagi memindahkan token ini.
              </p>
              <label className="check-row">
                <input type="checkbox" checked={confirmed}
                  onChange={(e) => setConfirmed(e.target.checked)} />
                <span>Saya memahami pencabutan ini transaksi on-chain dengan fee dan tidak bisa dibatalkan setelah terkirim.</span>
              </label>
              <label className="field">
                <span>Kata sandi vault untuk menandatangani</span>
                <input type="password" autoComplete="current-password" value={password}
                  onChange={(e) => setPassword(e.target.value)} />
              </label>
              <div className="btn-row">
                <button type="button" className="btn danger"
                  disabled={!!busy || !confirmed || !password}
                  onClick={() => void executeRevoke()}>
                  {busy === 'execute' ? 'Mencabut…' : 'Cabut Approval Sekarang'}
                </button>
                <button type="button" className="btn ghost" disabled={!!busy}
                  onClick={() => { setRevoking(null); setPreview(null); }}>
                  Batal
                </button>
              </div>
            </>
          ) : null}
          {result ? (
            <div className="inspect-box">
              <h3 className="subhead ok-text">Pencabutan Terkirim</h3>
              <KvRow label="Status">{txStatusLabel(result.status)}</KvRow>
              <KvRow label="Tx hash"><span className="mono break">{result.tx_hash}</span></KvRow>
              <div className="btn-row">
                <CopyButton text={result.tx_hash} label="Salin tx hash pencabutan" />
                {result.explorer_url ? (
                  <a className="btn small ghost" href={result.explorer_url} target="_blank" rel="noreferrer">
                    Lihat di explorer <Icon d={ICONS.external} />
                  </a>
                ) : null}
              </div>
            </div>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

/* ---------------- Token SPL & TRC-20 ---------------- */

interface ChainToken {
  key: string;
  symbol: string;
  name: string;
  contract: string; // mint (SPL) / contract (TRC-20)
  balanceDisplay: string | null;
  error: string | null;
  // v1.1.1 TRC-20: data cache saat TronGrid sibuk/429 (opsional dari backend)
  cachedAt?: string;
  stale?: boolean;
  cacheNote?: string;
}

type Trc20TokenExt = Trc20Token & {
  cached_at?: string | null;
  stale?: boolean;
  cache_note?: string | null;
};

/** Jam HH:MM lokal dari cached_at (ISO/epoch); fallback fmtDate. */
function fmtCacheTime(raw: string | undefined): string {
  if (!raw) return '';
  const epochMatch = /^epoch:(\d+)$/.exec(raw.trim());
  const d = epochMatch
    ? new Date(Number(epochMatch[1]) * 1000)
    : /^\d+$/.test(raw.trim())
      ? new Date(Number(raw.trim()) * (raw.trim().length <= 10 ? 1000 : 1))
      : new Date(raw);
  if (Number.isNaN(d.getTime())) return fmtDate(raw);
  return d.toLocaleTimeString('id-ID', { hour: '2-digit', minute: '2-digit' });
}

/**
 * Error 429/rate-limit spesifik dari backend sudah disanitasi di Rust dan
 * ditampilkan apa adanya; error lain tetap disanitasi + dipotong di UI.
 */
function displayChainError(raw: string): string {
  if (/\b429\b|rate.?limit|terlalu banyak permintaan|server sibuk|trongrid/i.test(raw)) {
    return raw.trim();
  }
  return sanitizeErrorText(raw);
}

function cacheNoteText(t: ChainToken): string {
  if (t.cacheNote?.trim()) return sanitizeErrorText(t.cacheNote);
  const jam = fmtCacheTime(t.cachedAt);
  return jam
    ? `Data terakhir ${jam}, server sibuk — saldo bisa sudah berubah.`
    : 'Data dari cache, server sibuk — saldo bisa sudah berubah.';
}

function ChainTokensSection({
  kind,
  receiveAddress,
  onExecuted,
}: {
  kind: 'spl' | 'trc20';
  receiveAddress: string;
  onExecuted: () => void;
}) {
  const isSpl = kind === 'spl';
  const title = isSpl ? 'Token Solana (SPL)' : 'Token TRON (TRC-20)';
  const nativeSymbol = isSpl ? 'SOL' : 'TRX';
  const [tokens, setTokens] = useState<ChainToken[] | null>(null);
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');
  const [selected, setSelected] = useState<ChainToken | null>(null);
  const [to, setTo] = useState('');
  const [amount, setAmount] = useState('');
  const [preview, setPreview] = useState<GenericPreview | null>(null);
  const [password, setPassword] = useState('');
  const [confirmed, setConfirmed] = useState(false);
  const [guardAcks, setGuardAcks] = useState<Record<string, boolean>>({});
  const [result, setResult] = useState<SendResult | null>(null);
  const [qr, setQr] = useState('');

  const refresh = useCallback(async () => {
    setBusy('list'); setError('');
    try {
      if (isSpl) {
        const res = await bridge.splTokens();
        setTokens(res.tokens.map((t: SplToken) => ({
          key: t.mint, symbol: t.symbol, name: t.name, contract: t.mint,
          balanceDisplay: t.balance_display, error: t.error,
        })));
      } else {
        const res = await bridge.trc20Tokens();
        setTokens(res.tokens.map((t: Trc20TokenExt) => ({
          key: t.contract, symbol: t.symbol, name: t.name, contract: t.contract,
          balanceDisplay: t.balance_display, error: t.error,
          cachedAt: t.cached_at ?? undefined, stale: t.stale, cacheNote: t.cache_note ?? undefined,
        })));
      }
    } catch (e) {
      // Simpan daftar lama bila ada (mis. TronGrid 429): lebih jujur
      // menampilkan data terakhir + error spesifik daripada daftar kosong.
      setError(e instanceof Error ? e.message : String(e));
      setTokens((prev) => prev ?? []);
    } finally {
      setBusy('');
    }
  }, [isSpl]);
  useEffect(() => { void refresh(); }, [refresh]);

  useEffect(() => {
    let alive = true;
    if (receiveAddress) {
      QRCode.toDataURL(receiveAddress, { width: 220, margin: 2 })
        .then((url) => { if (alive) setQr(url); })
        .catch(() => { if (alive) setQr(''); });
    }
    return () => { alive = false; };
  }, [receiveAddress]);

  const amountValid = /^\d+(\.\d+)?$/.test(amount.trim()) && Number(amount) > 0;
  // Signing Guard: guard backend dari pratinjau bila ada; fallback lokal
  // ringkasan transfer token (risiko rendah, tanpa checkbox tambahan).
  const sendAssessment = preview
    ? mergeGuard(normalizeBackendGuard(preview), (() => {
        const local = analyzeCalldata({ to: to.trim() || null, data: '0x' });
        local.summary = {
          function_name: `Transfer ${selected?.symbol ?? 'token'} (${isSpl ? 'SPL' : 'TRC-20'})`,
          token: selected?.symbol,
          amount_display: amount.trim() ? `${amount.trim()} ${selected?.symbol ?? ''}` : undefined,
          to: to.trim() || undefined,
          contract: selected?.contract,
        };
        return local;
      })())
    : null;
  const invalidate = () => { setPreview(null); setConfirmed(false); setGuardAcks({}); setResult(null); };

  const runPreview = async () => {
    if (!selected) return;
    setBusy('preview'); setError(''); setResult(null);
    try {
      const res = isSpl
        ? await bridge.splSendPreview(selected.contract, to.trim(), amount.trim())
        : await bridge.trc20SendPreview(selected.contract, to.trim(), amount.trim());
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
      const res = isSpl
        ? await bridge.splSendExecute(selected.contract, to.trim(), amount.trim(), password)
        : await bridge.trc20SendExecute(selected.contract, to.trim(), amount.trim(), password);
      setResult(res);
      setPassword('');
      setConfirmed(false);
      notifyUser(
        `Kirim ${selected.symbol} terkirim`,
        `${amount.trim()} ${selected.symbol} dikirim ke ${shortAddr(to.trim(), 8, 6)}.`,
      );
      watchTxStatus(res.tx_hash, `Kirim ${selected.symbol}`);
      onExecuted();
      void refresh();
    } catch (e) {
      setError(errText(e));
      notifyUser(`Kirim ${selected.symbol} gagal`, errText(e));
    } finally {
      setBusy('');
    }
  };

  return (
    <div className="card">
      <h2>{title}</h2>
      <p className="muted small-text">
        {isSpl
          ? 'Token SPL yang terdeteksi di alamat Solana wallet ini. Mengirim ke alamat yang belum punya akun token (ATA) bisa memerlukan rent SOL tambahan — pratinjau menampilkannya sebelum kamu menandatangani.'
          : 'Token TRC-20 yang terdeteksi di alamat TRON wallet ini. Transfer TRC-20 memakai energy/bandwidth; bila energy kurang, sebagian fee bisa dibakar dari saldo TRX — periksa pratinjau sebelum menandatangani.'}
      </p>
      {error ? <p className="error">{displayChainError(error)}</p> : null}
      {tokens === null ? (
        <p className="muted">Memuat token {isSpl ? 'SPL' : 'TRC-20'} dari jaringan…</p>
      ) : tokens.length === 0 ? (
        <p className="muted">
          Belum ada token {isSpl ? 'SPL' : 'TRC-20'} terdeteksi di alamat ini.
        </p>
      ) : (
        <div className="asset-list">
          {tokens.map((t, i) => (
            <button key={t.key} type="button" className="asset-card"
              style={{ animationDelay: `${Math.min(i, 12) * 55}ms` }}
              aria-label={`${t.symbol} ${t.name}, ketuk untuk kirim`}
              onClick={() => { setSelected(t); invalidate(); setTo(''); setAmount(''); }}>
              <span className="asset-logo-wrap" aria-hidden="true">
                <span className="asset-logo asset-logo-fallback">
                  {t.symbol.replace(/[^A-Za-z0-9]/g, '').slice(0, 2).toUpperCase() || '?'}
                </span>
                <span className="asset-net-badge">{isSpl ? 'SPL' : 'TRC-20'}</span>
              </span>
              <span className="asset-card-main">
                <span className="asset-card-name">
                  {t.name || t.symbol}
                  <span className="asset-card-symbol">{t.symbol}</span>
                </span>
                <span className="muted small-text block-text mono">
                  {isSpl ? 'Mint' : 'Contract'}: {shortAddr(t.contract, 8, 6)}
                </span>
                {t.stale || t.cacheNote ? (
                  <span className="cache-note block-text">
                    <span className="chip warn">Data cache</span>{' '}
                    <span className="muted small-text">{cacheNoteText(t)}</span>
                  </span>
                ) : null}
                {t.error ? (
                  <span className="error small-text block-text">{displayChainError(t.error)}</span>
                ) : null}
              </span>
              <span className="asset-card-side">
                <span className={t.balanceDisplay ? 'balance real' : 'balance'}>
                  {t.balanceDisplay ?? '—'}
                </span>
                <span className="muted small-text">{t.symbol}</span>
              </span>
            </button>
          ))}
        </div>
      )}
      <button type="button" className="btn ghost block" disabled={busy === 'list'}
        onClick={() => void refresh()}>
        <Icon d={ICONS.refresh} />
        {busy === 'list' ? 'Memuat ulang…' : `Refresh Token ${isSpl ? 'SPL' : 'TRC-20'}`}
      </button>

      <h3 className="subhead">Terima di Alamat {nativeSymbol}</h3>
      {receiveAddress ? (
        <>
          {qr ? (
            <div className="qr-wrap">
              <img className="qr-img" src={qr} alt={`QR alamat terima ${nativeSymbol}`} />
            </div>
          ) : null}
          <div className="mono break address-box">{receiveAddress}</div>
          <div className="btn-row">
            <CopyButton text={receiveAddress} label={`Salin alamat ${nativeSymbol}`} />
          </div>
          <p className="muted small-text">
            Alamat yang sama menerima {nativeSymbol} dan token {isSpl ? 'SPL' : 'TRC-20'} di
            jaringan {isSpl ? 'Solana' : 'TRON'}. Jangan kirim aset jaringan lain ke sini.
          </p>
        </>
      ) : (
        <p className="muted">Alamat {nativeSymbol} belum termuat.</p>
      )}

      {selected ? (
        <div className="inspect-box">
          <h3 className="subhead">Kirim {selected.symbol}</h3>
          <KvRow label={isSpl ? 'Mint' : 'Contract'}>
            <span className="mono break">{selected.contract}</span>
          </KvRow>
          <KvRow label="Saldo">{selected.balanceDisplay ?? '—'} {selected.symbol}</KvRow>
          {selected.stale || selected.cacheNote ? (
            <p className="warn-text small-text">
              Saldo di atas dari cache. {cacheNoteText(selected)} Pratinjau
              transaksi tetap memeriksa saldo/fee terbaru sebelum tanda tangan.
            </p>
          ) : null}
          <label className="field">
            <span>Alamat tujuan ({isSpl ? 'Solana' : 'TRON'})</span>
            <input type="text" autoCapitalize="none" autoCorrect="off" spellCheck={false}
              value={to} onChange={(e) => { setTo(e.target.value); invalidate(); }}
              placeholder={isSpl ? 'Alamat Solana penerima' : 'Alamat TRON penerima (T…)' } />
          </label>
          <label className="field">
            <span>Jumlah ({selected.symbol})</span>
            <input type="text" inputMode="decimal" autoCapitalize="none" autoCorrect="off"
              spellCheck={false} value={amount}
              onChange={(e) => { setAmount(e.target.value); invalidate(); }}
              placeholder="0.0" />
          </label>
          {amount && !amountValid ? (
            <p className="error">Jumlah harus angka lebih dari 0, gunakan titik untuk desimal.</p>
          ) : null}
          <Warning>
            Transaksi tidak bisa dibatalkan. Pastikan alamat tujuan jaringan{' '}
            {isSpl ? 'Solana' : 'TRON'} dan tokennya benar — mint/contract token
            palsu bisa meniru nama {selected.symbol}.
          </Warning>
          <div className="btn-row">
            <button type="button" className="btn primary"
              disabled={!!busy || !to.trim() || !amountValid}
              onClick={() => void runPreview()}>
              {busy === 'preview' ? 'Membuat pratinjau…' : 'Pratinjau Transaksi'}
            </button>
            <button type="button" className="btn ghost" disabled={!!busy}
              onClick={() => { setSelected(null); invalidate(); }}>
              Tutup
            </button>
          </div>
          {preview ? (
            <>
              <GenericPreviewView preview={preview} title="Pratinjau — Periksa Sebelum Kirim" />
              {sendAssessment ? (
                <SigningGuardPanel
                  assessment={sendAssessment}
                  acks={guardAcks}
                  onAckChange={(text, checked) =>
                    setGuardAcks((prev) => ({ ...prev, [text]: checked }))}
                />
              ) : null}
              {isSpl ? (
                <p className="muted small-text">
                  Bila penerima belum punya akun token untuk mint ini, rent ATA
                  dibayar dari saldo SOL-mu dan tampil di pratinjau/warning di atas.
                </p>
              ) : (
                <p className="muted small-text">
                  Bila energy tidak cukup, jaringan membakar TRX sebagai fee.
                  Pastikan saldo TRX cukup sebelum menandatangani.
                </p>
              )}
              <label className="check-row">
                <input type="checkbox" checked={confirmed}
                  onChange={(e) => setConfirmed(e.target.checked)} />
                <span>Saya sudah memeriksa alamat tujuan, jumlah, dan biaya di atas dan memahami transaksi tidak bisa dibatalkan.</span>
              </label>
              <label className="field">
                <span>Kata sandi vault untuk menandatangani</span>
                <input type="password" autoComplete="current-password" value={password}
                  onChange={(e) => setPassword(e.target.value)} />
              </label>
              {sendAssessment?.blocked ? (
                <p className="error">
                  Pengiriman diblokir pemeriksaan keamanan. Batalkan pratinjau ini
                  dan periksa kembali alamat serta tokennya.
                </p>
              ) : (
                <button type="button" className="btn primary block big"
                  disabled={!!busy || !confirmed || !password ||
                    (sendAssessment ? !guardAcksSatisfied(sendAssessment, guardAcks) : false)}
                  onClick={() => void execute()}>
                  {busy === 'execute' ? 'Mengirim…' : `Kirim ${amount.trim()} ${selected.symbol}`}
                </button>
              )}
            </>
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
            </div>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

export function SplTokensSection(props: { receiveAddress: string; onExecuted: () => void }) {
  return <ChainTokensSection kind="spl" {...props} />;
}
export function Trc20TokensSection(props: { receiveAddress: string; onExecuted: () => void }) {
  return <ChainTokensSection kind="trc20" {...props} />;
}

/* ---------------- Multi-Wallet ---------------- */

export function WalletSwitcher({
  wallets,
  activeWalletId,
  activeWalletName,
  onSwitch,
}: {
  wallets: WalletInfo[];
  activeWalletId: string | number | null;
  activeWalletName: string;
  onSwitch: (wallet: WalletInfo, password: string) => Promise<void>;
}) {
  const [target, setTarget] = useState<WalletInfo | null>(null);
  const [password, setPassword] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  if (wallets.length === 0) return null;
  return (
    <div className="card wallet-switcher">
      <div className="wallet-switcher-head">
        <Icon d={ICONS.wallet} />
        <div className="row-main">
          <div className="muted small-text">Wallet aktif</div>
          <div className="row-title">{activeWalletName || 'Wallet'}</div>
        </div>
        {wallets.length > 1 ? (
          <select className="wallet-select" aria-label="Ganti wallet aktif"
            value={String(activeWalletId ?? '')}
            onChange={(e) => {
              const w = wallets.find((x) => String(x.id) === e.target.value);
              if (w && String(w.id) !== String(activeWalletId)) {
                setTarget(w); setPassword(''); setError('');
              }
            }}>
            {wallets.map((w) => (
              <option key={String(w.id)} value={String(w.id)}>
                {w.name}{w.active ? ' (aktif)' : ''}
              </option>
            ))}
          </select>
        ) : (
          <span className="muted small-text">Tambah wallet lain di Pengaturan</span>
        )}
      </div>
      {target ? (
        <div className="inspect-box">
          <p>
            Ganti ke wallet <strong>{target.name}</strong>? Masukkan kata sandi
            wallet tujuan untuk membukanya. Wallet saat ini akan dikunci.
          </p>
          <label className="field">
            <span>Kata sandi wallet {target.name}</span>
            <input type="password" autoComplete="current-password" value={password}
              onChange={(e) => setPassword(e.target.value)} />
          </label>
          {error ? <p className="error">{error}</p> : null}
          <div className="btn-row">
            <button type="button" className="btn primary" disabled={busy || !password}
              onClick={async () => {
                setBusy(true); setError('');
                try {
                  await onSwitch(target, password);
                  setTarget(null); setPassword('');
                } catch (e) {
                  setError(errText(e));
                } finally {
                  setBusy(false);
                }
              }}>
              {busy ? 'Membuka wallet…' : `Buka ${target.name}`}
            </button>
            <button type="button" className="btn ghost" disabled={busy}
              onClick={() => { setTarget(null); setPassword(''); }}>
              Batal
            </button>
          </div>
        </div>
      ) : null}
    </div>
  );
}

export function WalletManager({
  wallets,
  activeWalletId,
  onSwitch,
  onChanged,
  renderAddWallet,
}: {
  wallets: WalletInfo[];
  activeWalletId: string | number | null;
  onSwitch: (wallet: WalletInfo, password: string) => Promise<void>;
  onChanged: () => Promise<void>;
  /** Form buat/impor wallet (alur chip frasa & slot yang sama seperti onboarding). */
  renderAddWallet: (onDone: (addrs: Address[]) => void) => React.ReactNode;
}) {
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');
  const [msg, setMsg] = useState('');
  const [renaming, setRenaming] = useState<WalletInfo | null>(null);
  const [renameDraft, setRenameDraft] = useState('');
  const [deleting, setDeleting] = useState<WalletInfo | null>(null);
  const [deletePassword, setDeletePassword] = useState('');
  const [deleteAck, setDeleteAck] = useState(false);
  const [switchTarget, setSwitchTarget] = useState<WalletInfo | null>(null);
  const [switchPassword, setSwitchPassword] = useState('');
  const [adding, setAdding] = useState(false);
  const [newName, setNewName] = useState('');

  const doRename = async () => {
    if (!renaming) return;
    setBusy('rename'); setError(''); setMsg('');
    try {
      await bridge.renameWallet(renaming.id, renameDraft.trim());
      setRenaming(null);
      setMsg('Nama wallet diperbarui.');
      await onChanged();
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const doDelete = async () => {
    if (!deleting) return;
    setBusy('delete'); setError(''); setMsg('');
    try {
      await bridge.deleteWallet(deleting.id, deletePassword);
      setDeleting(null); setDeletePassword(''); setDeleteAck(false);
      setMsg(`Wallet "${deleting.name}" dihapus dari perangkat ini.`);
      await onChanged();
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const doSwitch = async () => {
    if (!switchTarget) return;
    setBusy('switch'); setError('');
    try {
      await onSwitch(switchTarget, switchPassword);
      setSwitchTarget(null); setSwitchPassword('');
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  return (
    <div className="card" id="kelola-wallet">
      <h2>Wallet Saya</h2>
      <p className="muted small-text">
        Setiap wallet punya frasa pemulihan dan kata sandi sendiri. Hanya satu
        wallet aktif dalam satu waktu; mengganti wallet meminta kata sandi
        wallet tujuan.
      </p>
      {error ? <p className="error">{error}</p> : null}
      {msg ? <p className="ok-text">{msg}</p> : null}
      {wallets.length === 0 ? (
        <p className="muted">Daftar wallet belum termuat.</p>
      ) : (
        wallets.map((w) => {
          const isActive = String(w.id) === String(activeWalletId) || w.active;
          return (
            <div className="row-item" key={String(w.id)}>
              <div className="row-main">
                <div className="row-title">
                  {w.name}
                  {isActive ? <span className="chip ok approval-chip">AKTIF</span> : null}
                </div>
                <div className="muted small-text">Dibuat: {fmtDate(w.created_at)}</div>
                <div className="btn-row">
                  {!isActive ? (
                    <button type="button" className="btn small primary" disabled={!!busy}
                      onClick={() => { setSwitchTarget(w); setSwitchPassword(''); setError(''); }}>
                      Buka Wallet Ini
                    </button>
                  ) : null}
                  <button type="button" className="btn small ghost" disabled={!!busy}
                    onClick={() => { setRenaming(w); setRenameDraft(w.name); setError(''); }}>
                    <Icon d={ICONS.edit} /> Ganti Nama
                  </button>
                  <button type="button" className="btn small danger-ghost" disabled={!!busy}
                    onClick={() => {
                      setDeleting(w); setDeletePassword(''); setDeleteAck(false); setError('');
                    }}>
                    Hapus
                  </button>
                </div>
              </div>
            </div>
          );
        })
      )}

      {switchTarget ? (
        <div className="inspect-box">
          <h3 className="subhead">Buka Wallet {switchTarget.name}</h3>
          <label className="field">
            <span>Kata sandi wallet {switchTarget.name}</span>
            <input type="password" autoComplete="current-password" value={switchPassword}
              onChange={(e) => setSwitchPassword(e.target.value)} />
          </label>
          <div className="btn-row">
            <button type="button" className="btn primary" disabled={!!busy || !switchPassword}
              onClick={() => void doSwitch()}>
              {busy === 'switch' ? 'Membuka…' : 'Buka Wallet'}
            </button>
            <button type="button" className="btn ghost" disabled={!!busy}
              onClick={() => setSwitchTarget(null)}>
              Batal
            </button>
          </div>
        </div>
      ) : null}

      {renaming ? (
        <div className="inspect-box">
          <h3 className="subhead">Ganti Nama Wallet</h3>
          <label className="field">
            <span>Nama baru</span>
            <input type="text" value={renameDraft}
              onChange={(e) => setRenameDraft(e.target.value)} />
          </label>
          <div className="btn-row">
            <button type="button" className="btn primary"
              disabled={!!busy || !renameDraft.trim()}
              onClick={() => void doRename()}>
              {busy === 'rename' ? 'Menyimpan…' : 'Simpan Nama'}
            </button>
            <button type="button" className="btn ghost" disabled={!!busy}
              onClick={() => setRenaming(null)}>
              Batal
            </button>
          </div>
        </div>
      ) : null}

      {deleting ? (
        <div className="inspect-box danger-box">
          <h3 className="subhead danger-text">Hapus Wallet {deleting.name}</h3>
          <Warning>
            Menghapus wallet menghapus vault terenkripsinya dari perangkat ini.
            Aset on-chain TIDAK hilang, tetapi satu-satunya cara mengaksesnya lagi
            adalah frasa pemulihan wallet ini. Tanpa frasa itu, aset hilang
            permanen dan tidak ada yang bisa memulihkannya — termasuk NEXORA.
          </Warning>
          <label className="check-row">
            <input type="checkbox" checked={deleteAck}
              onChange={(e) => setDeleteAck(e.target.checked)} />
            <span>
              Saya sudah mencatat frasa pemulihan wallet {deleting.name} secara
              offline dan memahami penghapusan ini tidak bisa dibatalkan.
            </span>
          </label>
          <label className="field">
            <span>Kata sandi wallet {deleting.name} untuk menghapus</span>
            <input type="password" autoComplete="current-password" value={deletePassword}
              onChange={(e) => setDeletePassword(e.target.value)} />
          </label>
          <div className="btn-row">
            <button type="button" className="btn danger"
              disabled={!!busy || !deleteAck || !deletePassword}
              onClick={() => void doDelete()}>
              {busy === 'delete' ? 'Menghapus…' : 'Hapus Wallet Permanen'}
            </button>
            <button type="button" className="btn ghost" disabled={!!busy}
              onClick={() => setDeleting(null)}>
              Batal
            </button>
          </div>
        </div>
      ) : null}

      {!adding ? (
        <>
          <label className="field">
            <span>Nama wallet baru (opsional)</span>
            <input type="text" value={newName} onChange={(e) => setNewName(e.target.value)}
              placeholder="mis. Wallet Tabungan" />
          </label>
          <button type="button" className="btn primary block"
            onClick={() => { setAdding(true); setError(''); setMsg(''); }}>
            <Icon d={ICONS.plus} /> Tambah Wallet (Buat Baru / Impor Frasa)
          </button>
        </>
      ) : (
        <div className="embedded-onboarding">
          <p className="muted small-text">
            Wallet baru akan menjadi wallet aktif setelah selesai
            {newName.trim() ? <> dan diberi nama <strong>{newName.trim()}</strong></> : null}.
          </p>
          {renderAddWallet(async () => {
            setAdding(false);
            try {
              if (newName.trim()) {
                const res = await bridge.listWallets();
                const active = res.wallets.find((w) => w.active) ??
                  res.wallets.find((w) => String(w.id) === String(res.active_wallet_id));
                if (active) await bridge.renameWallet(active.id, newName.trim());
              }
              setNewName('');
              setMsg('Wallet baru ditambahkan dan aktif.');
            } catch (e) {
              setError(`Wallet ditambahkan, tetapi pemberian nama gagal: ${errText(e)}`);
            }
            await onChanged();
          })}
          <button type="button" className="btn ghost block" onClick={() => setAdding(false)}>
            Batal Tambah Wallet
          </button>
        </div>
      )}
    </div>
  );
}

/* ---------------- Notifikasi & Background ---------------- */

export function NotificationsSection({
  settings,
  relayUrl,
  onSettingsChange,
}: {
  settings: WalletSettings | null;
  relayUrl: string;
  onSettingsChange: (patch: Partial<WalletSettings>) => void;
}) {
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');
  const [msg, setMsg] = useState('');
  const [bgStatus, setBgStatus] = useState<{ running: boolean; relayConnected: boolean } | null>(null);

  const refreshBg = useCallback(async () => {
    setBgStatus(await bridge.backgroundStatus());
  }, []);
  useEffect(() => { void refreshBg(); }, [refreshBg]);

  const toggleNotifications = async (enabled: boolean) => {
    setBusy('notif'); setError(''); setMsg('');
    try {
      if (enabled) {
        const granted = await bridge.requestNotificationPermission();
        if (!granted) {
          setError(
            'Izin notifikasi ditolak sistem. Aktifkan izin notifikasi NEXORA Wallet di Pengaturan Android > Aplikasi, lalu coba lagi.',
          );
          return;
        }
      }
      await bridge.setNotifications(enabled);
      onSettingsChange({ notifications_enabled: enabled });
      setMsg(enabled
        ? 'Notifikasi transaksi aktif. Kamu akan diberi tahu saat kirim/swap/cabut approval terkirim, terkonfirmasi, atau gagal.'
        : 'Notifikasi transaksi nonaktif.');
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const toggleBackground = async (enabled: boolean) => {
    setBusy('bg'); setError(''); setMsg('');
    try {
      if (enabled) {
        const granted = await bridge.requestNotificationPermission();
        if (!granted) {
          setError(
            'Layanan latar belakang memerlukan izin notifikasi (notifikasi permanen foreground service). Aktifkan izinnya di Pengaturan Android > Aplikasi > NEXORA Wallet.',
          );
          return;
        }
      }
      await bridge.setBackgroundServiceSetting(enabled);
      await bridge.setBackgroundService(enabled, relayUrl);
      onSettingsChange({ background_service_enabled: enabled });
      await refreshBg();
      setMsg(enabled
        ? 'Layanan latar belakang aktif: relay MCP dijaga tetap hidup dan saldo dipantau berkala untuk notifikasi perubahan berarti. Notifikasi permanen akan tampil selama layanan berjalan.'
        : 'Layanan latar belakang nonaktif. Relay MCP bisa terputus saat aplikasi ditutup.');
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  return (
    <div className="card">
      <h2>Notifikasi &amp; Latar Belakang</h2>
      <label className="check-row toggle-row">
        <input type="checkbox"
          checked={settings?.notifications_enabled ?? false}
          disabled={!!busy || !settings}
          onChange={(e) => void toggleNotifications(e.target.checked)} />
        <span>
          Notifikasi transaksi
          <span className="muted small-text block-text">
            Pemberitahuan lokal saat transaksi kirim/swap/cabut approval
            terkirim, terkonfirmasi, atau gagal, dan saat saldo aset utama
            berubah berarti. Notifikasi dibuat di perangkat, bukan dari server.
          </span>
        </span>
      </label>
      <label className="check-row toggle-row">
        <input type="checkbox"
          checked={settings?.background_service_enabled ?? false}
          disabled={!!busy || !settings}
          onChange={(e) => void toggleBackground(e.target.checked)} />
        <span>
          Jaga relay tetap hidup (foreground service)
          <span className="muted small-text block-text">
            Menjalankan layanan latar belakang dengan notifikasi permanen agar
            relay MCP AI Assistant tetap terhubung dan saldo terpantau berkala
            (sekitar tiap 90 detik) walau aplikasi tidak dibuka. Memakai sedikit
            baterai tambahan.
          </span>
        </span>
      </label>
      {bgStatus ? (
        <div className="status-line">
          <span className={bgStatus.running ? 'dot ok' : 'dot off'} />
          <span>
            {bgStatus.running
              ? `Layanan latar belakang berjalan${bgStatus.relayConnected ? ', relay terhubung' : ', relay belum terhubung'}.`
              : 'Layanan latar belakang tidak berjalan.'}
          </span>
        </div>
      ) : null}
      <div className="inspect-box">
        <h3 className="subhead">Di HP Xiaomi/HyperOS</h3>
        <p className="muted small-text">
          HyperOS agresif mematikan aplikasi latar belakang. Bila relay sering
          terputus: buka Pengaturan Android &gt; Aplikasi &gt; NEXORA Wallet,
          aktifkan <strong>Mulai otomatis (Autostart)</strong>, setel penghemat
          baterai ke <strong>Tidak ada pembatasan</strong>, dan kunci aplikasi di
          layar Recent (tahan kartu aplikasi &gt; ikon gembok). Tanpa itu,
          layanan bisa dimatikan sistem sewaktu-waktu.
        </p>
      </div>
      {error ? <p className="error">{error}</p> : null}
      {msg ? <p className="ok-text">{msg}</p> : null}
      <button type="button" className="btn ghost block" disabled={!!busy}
        onClick={() => void refreshBg()}>
        <Icon d={ICONS.refresh} /> Periksa Status Layanan
      </button>
    </div>
  );
}

/* ---------------- Backup Terenkripsi ---------------- */

export function BackupSection({ onImported }: { onImported: () => Promise<void> }) {
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');
  const [msg, setMsg] = useState('');
  const [exportPassword, setExportPassword] = useState('');
  const [exportConfirm, setExportConfirm] = useState('');
  const [picked, setPicked] = useState<{ filename: string; contentBase64: string } | null>(null);
  const [importPassword, setImportPassword] = useState('');
  const [preview, setPreview] = useState<BackupPreview | null>(null);
  const [mode, setMode] = useState<'add' | 'replace'>('add');
  const [replaceAck, setReplaceAck] = useState(false);

  const doExport = async () => {
    setBusy('export'); setError(''); setMsg('');
    try {
      const res = await bridge.backupExport(exportPassword);
      await bridge.saveBackupFile(res.filename, res.content_base64);
      setExportPassword(''); setExportConfirm('');
      setMsg(`Backup "${res.filename}" dibuat. Simpan file dan kata sandi backup di tempat aman yang terpisah.`);
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const pick = async () => {
    setBusy('pick'); setError(''); setMsg(''); setPreview(null);
    try {
      const res = await bridge.pickBackupFile();
      if (res.cancelled) return;
      if (res.error || !res.contentBase64) {
        setError(res.error || 'File backup tidak terbaca.');
        return;
      }
      setPicked({ filename: res.filename || 'backup', contentBase64: res.contentBase64 });
      setMsg(`File "${res.filename || 'backup'}" dipilih. Masukkan kata sandi backup untuk melihat isinya.`);
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const doPreview = async () => {
    if (!picked) return;
    setBusy('preview'); setError('');
    try {
      setPreview(await bridge.backupPreview(picked.contentBase64, importPassword));
    } catch (e) {
      setPreview(null);
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const doImport = async () => {
    if (!picked || !preview) return;
    setBusy('import'); setError('');
    try {
      await bridge.backupImport(picked.contentBase64, importPassword, mode);
      setPicked(null); setPreview(null); setImportPassword(''); setReplaceAck(false);
      setMsg('Backup terimpor. Wallet dikunci; buka dengan kata sandi wallet dari backup.');
      await onImported();
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  return (
    <div className="card" id="backup-terenkripsi">
      <h2>Backup Terenkripsi</h2>
      <p className="muted small-text">
        Backup berisi vault wallet terenkripsi dengan kata sandi backup yang
        kamu tentukan. Siapa pun yang memegang file <em>dan</em> kata sandinya
        menguasai asetmu — simpan keduanya terpisah dan jangan unggah ke cloud
        publik/chat.
      </p>
      {error ? <p className="error">{error}</p> : null}
      {msg ? <p className="ok-text">{msg}</p> : null}

      <h3 className="subhead">Ekspor Backup</h3>
      <label className="field">
        <span>Kata sandi backup (minimal 8 karakter)</span>
        <input type="password" autoComplete="new-password" value={exportPassword}
          onChange={(e) => setExportPassword(e.target.value)} />
      </label>
      <label className="field">
        <span>Konfirmasi kata sandi backup</span>
        <input type="password" autoComplete="new-password" value={exportConfirm}
          onChange={(e) => setExportConfirm(e.target.value)} />
      </label>
      {exportConfirm && exportConfirm !== exportPassword ? (
        <p className="error">Konfirmasi kata sandi backup tidak sama.</p>
      ) : null}
      <button type="button" className="btn primary block"
        disabled={!!busy || exportPassword.length < 8 || exportConfirm !== exportPassword}
        onClick={() => void doExport()}>
        <Icon d={ICONS.download} />
        {busy === 'export' ? 'Membuat backup…' : 'Ekspor & Simpan File Backup'}
      </button>

      <h3 className="subhead">Impor Backup</h3>
      <button type="button" className="btn ghost block" disabled={!!busy}
        onClick={() => void pick()}>
        <Icon d={ICONS.upload} />
        {busy === 'pick' ? 'Membuka pemilih file…' : 'Pilih File Backup'}
      </button>
      {picked ? (
        <div className="inspect-box">
          <KvRow label="File">{picked.filename}</KvRow>
          <label className="field">
            <span>Kata sandi backup</span>
            <input type="password" autoComplete="current-password" value={importPassword}
              onChange={(e) => { setImportPassword(e.target.value); setPreview(null); }} />
          </label>
          <button type="button" className="btn ghost block"
            disabled={!!busy || !importPassword}
            onClick={() => void doPreview()}>
            {busy === 'preview' ? 'Membaca isi backup…' : 'Lihat Isi Backup'}
          </button>
          {preview ? (
            <>
              <h4 className="subhead">Isi Backup</h4>
              {preview.wallets.length === 0 ? (
                <p className="muted">Backup tidak berisi wallet.</p>
              ) : (
                preview.wallets.map((w, i) => (
                  <KvRow key={i} label={w.name}>{fmtDate(w.created_at)}</KvRow>
                ))
              )}
              {Object.entries(preview.counts ?? {}).map(([k, v]) => (
                <KvRow key={k} label={k.replace(/_/g, ' ')}>{v}</KvRow>
              ))}
              <span className="field-label">Cara impor</span>
              <div className="segmented" role="group" aria-label="Mode impor backup">
                <button type="button" className={mode === 'add' ? 'seg active' : 'seg'}
                  aria-pressed={mode === 'add'} onClick={() => setMode('add')}>
                  Tambah sebagai wallet baru
                </button>
                <button type="button" className={mode === 'replace' ? 'seg active' : 'seg'}
                  aria-pressed={mode === 'replace'} onClick={() => setMode('replace')}>
                  Ganti semua
                </button>
              </div>
              {mode === 'replace' ? (
                <>
                  <Warning>
                    Mode Ganti semua menghapus SEMUA wallet yang ada di perangkat
                    ini dan menggantinya dengan isi backup. Wallet yang frasa
                    pemulihannya tidak kamu catat akan hilang permanen.
                  </Warning>
                  <label className="check-row">
                    <input type="checkbox" checked={replaceAck}
                      onChange={(e) => setReplaceAck(e.target.checked)} />
                    <span>Saya paham semua wallet saat ini akan diganti dan sudah mencatat frasa pemulihannya.</span>
                  </label>
                </>
              ) : (
                <p className="muted small-text">
                  Wallet dari backup ditambahkan di samping wallet yang sudah ada.
                </p>
              )}
              <button type="button" className={mode === 'replace' ? 'btn danger block' : 'btn primary block'}
                disabled={!!busy || (mode === 'replace' && !replaceAck)}
                onClick={() => void doImport()}>
                {busy === 'import'
                  ? 'Mengimpor backup…'
                  : mode === 'replace' ? 'Ganti Semua dengan Backup' : 'Impor sebagai Wallet Baru'}
              </button>
            </>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

/* ---------------- WalletConnect v2 ---------------- */

export type WcStatus = 'off' | 'loading' | 'ready' | 'error';


export function WalletConnectSection({
  projectId,
  onSaveProjectId,
  status,
  statusError,
  sessions,
  onPair,
  onDisconnect,
}: {
  projectId: string;
  onSaveProjectId: (id: string) => Promise<void>;
  status: WcStatus;
  statusError: string;
  sessions: WcSessionInfo[];
  onPair: (uri: string) => Promise<void>;
  onDisconnect: (topic: string) => Promise<void>;
}) {
  const [draftId, setDraftId] = useState(projectId || DEFAULT_WC_PROJECT_ID);
  const [uri, setUri] = useState('');
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');
  const [msg, setMsg] = useState('');
  useEffect(() => { setDraftId(projectId || DEFAULT_WC_PROJECT_ID); }, [projectId]);

  const usingDefault = projectId.trim().length === 0;
  const uriValid = parseWcUri(uri) !== null;

  const saveId = async () => {
    setBusy('save-id'); setError(''); setMsg('');
    try {
      await onSaveProjectId(draftId.trim());
      setMsg(draftId.trim()
        ? 'Project ID tersimpan. WalletConnect diaktifkan dengan Project ID ini…'
        : 'Project ID dikosongkan; WalletConnect memakai Project ID bawaan.');
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const pair = async (rawUri: string) => {
    if (!parseWcUri(rawUri)) {
      setError('URI pairing tidak valid. URI WalletConnect diawali "wc:" dan berisi topic, relay-protocol, dan symKey.');
      return;
    }
    setBusy('pair'); setError(''); setMsg('');
    try {
      await onPair(rawUri.trim());
      setUri('');
      setMsg('Pairing dikirim. Tunggu proposal sesi dari dApp untuk kamu setujui/tolak manual.');
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  const scan = async () => {
    setBusy('scan'); setError(''); setMsg('');
    try {
      const res = await bridge.scanQr();
      if (res.cancelled) return;
      if (res.error || !res.text) {
        setError(res.error || 'QR tidak terbaca. Coba lagi atau tempel URI pairing manual.');
        return;
      }
      setUri(res.text.trim());
      await pair(res.text.trim());
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  return (
    <div className="card" id="walletconnect">
      <h2>WalletConnect v2</h2>
      {sessions.length > 0 ? (
        <div className="warn-box" role="alert">
          <Icon d={ICONS.alert} />
          <div>
            <strong>{sessions.length} sesi dApp masih aktif</strong> (
            {sessions.map((x) => x.peerName).join(', ')}). Sesi aktif bisa
            mengirim permintaan tanda tangan kapan pun. Putuskan sesi yang sudah
            tidak dipakai di daftar “Sesi Aktif” di bawah — terutama setelah
            selesai memakai dApp.
          </div>
        </div>
      ) : null}
      <p className="muted small-text">
        Hubungkan wallet ke dApp lewat WalletConnect. Setiap proposal sesi dan
        permintaan tanda tangan/transaksi SELALU ditampilkan untuk persetujuan
        manual + kata sandi — tidak ada auto-sign.
      </p>
      <div className="status-line">
        <span className={status === 'ready' ? 'dot ok' : 'dot off'} />
        <span>
          {status === 'ready'
              ? 'WalletConnect aktif dan siap pairing.'
              : status === 'loading'
                ? 'Mengaktifkan WalletConnect…'
                : status === 'error'
                  ? 'WalletConnect gagal aktif.'
                  : 'WalletConnect belum aktif.'}
        </span>
      </div>
      {statusError ? <p className="error">{statusError}</p> : null}
      <label className="field">
        <span>WalletConnect Project ID</span>
        <input type="text" autoCapitalize="none" autoCorrect="off" spellCheck={false}
          value={draftId} onChange={(e) => setDraftId(e.target.value)}
          placeholder="Project ID dari cloud.walletconnect.com" />
      </label>
      <p className="muted small-text">
        {usingDefault
          ? 'Sedang memakai Project ID bawaan aplikasi, jadi WalletConnect langsung bisa pairing. '
          : 'Sedang memakai Project ID yang kamu simpan. '}
        Mau pakai milikmu sendiri? Buat gratis di{' '}
        <strong>cloud.walletconnect.com</strong>, buat project baru, lalu salin
        Project ID-nya ke sini dan simpan. Mengosongkan kolom ini kembali ke
        Project ID bawaan.
      </p>
      <button type="button" className="btn primary block"
        disabled={!!busy || draftId.trim() === (projectId.trim() || DEFAULT_WC_PROJECT_ID)}
        onClick={() => void saveId()}>
        {busy === 'save-id' ? 'Menyimpan…' : 'Simpan Project ID'}
      </button>

      <h3 className="subhead">Pairing dApp</h3>
      <label className="field">
        <span>URI pairing (wc:…)</span>
        <textarea rows={3} autoCapitalize="none" autoCorrect="off" spellCheck={false}
          value={uri} onChange={(e) => setUri(e.target.value)}
          placeholder="wc:…@2?relay-protocol=irn&symKey=…" />
      </label>
      {uri && !uriValid ? (
        <p className="error">URI ini belum terbaca sebagai URI pairing WalletConnect yang valid.</p>
      ) : null}
      {error ? <p className="error">{error}</p> : null}
      {msg ? <p className="ok-text">{msg}</p> : null}
      <div className="btn-row">
        <button type="button" className="btn primary"
          disabled={!!busy || status !== 'ready'}
          onClick={() => void scan()}>
          <Icon d={ICONS.qr} />
          {busy === 'scan' ? 'Membuka kamera…' : 'Scan QR dApp'}
        </button>
        <button type="button" className="btn ghost"
          disabled={!!busy || status !== 'ready' || !uriValid}
          onClick={() => void pair(uri)}>
          {busy === 'pair' ? 'Pairing…' : 'Pairing dari URI'}
        </button>
      </div>
      {status !== 'ready' ? (
        <p className="muted small-text">
          Pairing aktif setelah status WalletConnect siap. Periksa koneksi
          internet bila lama.
        </p>
      ) : null}

      <h3 className="subhead">Sesi Aktif</h3>
      {sessions.length === 0 ? (
        <p className="muted">Belum ada sesi dApp terhubung.</p>
      ) : (
        sessions.map((s) => (
          <div className="row-item" key={s.topic}>
            <div className="row-main">
              <div className="row-title">{s.peerName}</div>
              {s.peerUrl ? <div className="muted small-text break">{s.peerUrl}</div> : null}
              <div className="muted small-text">
                Jaringan: {s.chains.length ? s.chains.map(chainLabel).join(', ') : '—'}
              </div>
              {s.expiry ? (
                <div className="muted small-text">
                  Kedaluwarsa: {fmtDate(new Date(s.expiry * 1000).toISOString())}
                </div>
              ) : null}
            </div>
            <button type="button" className="btn small danger-ghost" disabled={!!busy}
              onClick={async () => {
                setBusy(`dc-${s.topic}`); setError('');
                try {
                  await onDisconnect(s.topic);
                  setMsg(`Sesi ${s.peerName} diputuskan.`);
                } catch (e) {
                  setError(errText(e));
                } finally {
                  setBusy('');
                }
              }}>
              {busy === `dc-${s.topic}` ? 'Memutuskan…' : 'Putuskan'}
            </button>
          </div>
        ))
      )}
    </div>
  );
}

export function WcProposalModal({
  proposal,
  onApprove,
  onReject,
}: {
  proposal: WcProposal;
  onApprove: (id: number) => Promise<void>;
  onReject: (id: number) => Promise<void>;
}) {
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');
  const act = async (kind: 'approve' | 'reject') => {
    setBusy(kind); setError('');
    try {
      if (kind === 'approve') await onApprove(proposal.id);
      else await onReject(proposal.id);
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };
  return (
    <div className="modal-overlay" role="dialog" aria-modal="true"
      aria-label="Proposal sesi WalletConnect">
      <div className="modal-card">
        <h2 className="modal-title">Permintaan Koneksi dApp</h2>
        <div className="guard-domain">
          <span className="muted small-text">dApp yang meminta koneksi</span>
          <span className="guard-domain-name break">
            {proposal.peerUrl || proposal.peerName}
          </span>
          {proposal.peerUrl ? (
            <span className="muted small-text">{proposal.peerName}</span>
          ) : null}
          <span className="chip warn">Sesi baru — pertama kali terhubung</span>
        </div>
        <KvRow label="dApp">{proposal.peerName}</KvRow>
        {proposal.peerUrl ? (
          <KvRow label="Situs"><span className="break">{proposal.peerUrl}</span></KvRow>
        ) : null}
        <KvRow label="Jaringan diminta">
          {[...proposal.requiredChains, ...proposal.optionalChains].length
            ? [...new Set([...proposal.requiredChains, ...proposal.optionalChains])]
                .map(chainLabel).join(', ')
            : '—'}
        </KvRow>
        <KvRow label="Metode diminta">
          {proposal.methods.length ? proposal.methods.join(', ') : '—'}
        </KvRow>
        {proposal.unsupportedRequiredChains.length > 0 ? (
          <Warning>
            dApp ini mewajibkan jaringan yang tidak didukung NEXORA Wallet:{' '}
            {proposal.unsupportedRequiredChains.map(chainLabel).join(', ')}.
            Proposal ini hanya bisa ditolak.
          </Warning>
        ) : null}
        <p className="muted small-text">
          Menyetujui hanya membagikan alamat publikmu ke dApp ini. Setiap tanda
          tangan dan transaksi tetap meminta persetujuan manual + kata sandi
          terpisah, lengkap dengan pemeriksaan pola drain (unlimited approve,
          setApprovalForAll, permit, blind signing). Pastikan nama dan situs
          dApp sesuai yang kamu buka — dApp palsu meniru nama/situs terkenal.
        </p>
        {proposal.methods.some((m) =>
          ['eth_sendTransaction', 'eth_signTypedData_v4', 'personal_sign'].includes(m)) ? (
          <p className="warn-text small-text">
            dApp ini akan bisa meminta tanda tangan/transaksi. Kamu selalu bisa
            menolak tiap permintaan dan memutuskan sesi ini kapan pun di
            Pengaturan → WalletConnect.
          </p>
        ) : null}
        <p className="guard-education">
          Ingat: dApp yang sah <strong>tidak pernah</strong> meminta frasa
          pemulihan (seed phrase) atau kunci privat.
        </p>
        {error ? <p className="error">{error}</p> : null}
        <div className="btn-row">
          <button type="button" className="btn primary"
            disabled={!!busy || proposal.unsupportedRequiredChains.length > 0}
            onClick={() => void act('approve')}>
            {busy === 'approve' ? 'Menyetujui…' : 'Setujui Koneksi'}
          </button>
          <button type="button" className="btn danger" disabled={!!busy}
            onClick={() => void act('reject')}>
            {busy === 'reject' ? 'Menolak…' : 'Tolak'}
          </button>
        </div>
      </div>
    </div>
  );
}

export function WcRequestModal({
  request,
  peerUrl,
  isNewSession,
  onApprove,
  onReject,
}: {
  request: WcRequest;
  peerUrl?: string;
  isNewSession?: boolean;
  onApprove: (request: WcRequest, password: string, meta?: { guardAcknowledged: boolean; peerUrl?: string }) => Promise<void>;
  onReject: (request: WcRequest) => Promise<void>;
}) {
  const [password, setPassword] = useState('');
  const [busy, setBusy] = useState('');
  const [error, setError] = useState('');
  const [guardAcks, setGuardAcks] = useState<Record<string, boolean>>({});
  const [backendGuard, setBackendGuard] = useState<ReturnType<typeof normalizeBackendGuard>>(null);

  // Guard backend bila tersedia: field guard pada request, atau command
  // analyze_signing opsional di bridge (bentuk argumen defensif; kegagalan
  // diabaikan karena analisis lokal tetap melindungi).
  useEffect(() => {
    let alive = true;
    const embedded = normalizeBackendGuard(request);
    if (embedded) {
      setBackendGuard(embedded);
      return () => { alive = false; };
    }
    const analyze = bridge.analyzeSigning;
    if (typeof analyze === 'function') {
      const networkId = caipChainToNetwork(request.chainId) ?? undefined;
      const args: Parameters<typeof analyze>[0] = { network_id: networkId, source: 'walletconnect' };
      if (request.method === 'personal_sign') {
        args.kind = 'personal_sign';
        args.message = personalSignParts(request.params)?.message ?? '';
      } else if (request.method === 'eth_signTypedData_v4') {
        const params = Array.isArray(request.params) ? request.params : [];
        args.kind = 'typed_data';
        args.typed_data_json = typeof params[1] === 'string' ? params[1] : JSON.stringify(params[1] ?? {});
      } else if (request.method === 'eth_sendTransaction') {
        const sum = summarizeWcTransaction(request.params);
        args.kind = 'transaction';
        args.to = sum?.to;
        args.value_wei = sum?.valueWei;
        args.data = sum?.data;
      }
      analyze(args)
        .then((res) => { if (alive) setBackendGuard(normalizeBackendGuard(res)); })
        .catch(() => { /* fallback lokal */ });
    }
    return () => { alive = false; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [request.id, request.topic]);

  const network = caipChainToNetwork(request.chainId);
  const supported =
    network !== null &&
    ['personal_sign', 'eth_signTypedData_v4', 'eth_sendTransaction'].includes(request.method);

  let detail: React.ReactNode = null;
  if (request.method === 'personal_sign') {
    const parts = personalSignParts(request.params);
    const decoded = parts ? decodeSignMessage(parts.message) : null;
    detail = parts ? (
      <>
        <KvRow label="Alamat penanda tangan">
          <span className="mono break">{parts.address}</span>
        </KvRow>
        <h4 className="subhead">Isi Pesan yang Ditandatangani</h4>
        <div className="address-box mono break wc-message">{decoded?.text}</div>
        {decoded?.isHex && decoded.text.startsWith('0x') ? (
          <p className="warn-text">
            Pesan ini data biner/hex yang tidak bisa dibaca sebagai teks. Jangan
            tanda tangani bila kamu tidak tahu persis isinya.
          </p>
        ) : null}
      </>
    ) : <p className="error">Parameter personal_sign tidak terbaca.</p>;
  } else if (request.method === 'eth_signTypedData_v4') {
    const params = Array.isArray(request.params) ? request.params : [];
    const raw = typeof params[1] === 'string' ? params[1] : JSON.stringify(params[1] ?? {}, null, 2);
    let pretty = raw;
    try { pretty = JSON.stringify(JSON.parse(raw), null, 2); } catch { /* tampil apa adanya */ }
    detail = (
      <>
        {typeof params[0] === 'string' ? (
          <KvRow label="Alamat penanda tangan">
            <span className="mono break">{params[0]}</span>
          </KvRow>
        ) : null}
        <h4 className="subhead">Data Terstruktur (EIP-712)</h4>
        <pre className="address-box wc-typed">{pretty.slice(0, 4000)}</pre>
        <Warning>
          Tanda tangan data terstruktur bisa memberi izin memindahkan token
          (mis. permit) tanpa transaksi terlihat. Baca domain, spender, dan
          jumlahnya; tolak bila tidak kamu kenali.
        </Warning>
      </>
    );
  } else if (request.method === 'eth_sendTransaction') {
    const sum = summarizeWcTransaction(request.params);
    detail = sum ? (
      <>
        <KvRow label="Ke"><span className="mono break">{sum.to}</span></KvRow>
        <KvRow label="Nilai">{sum.valueEther} (native, {sum.valueWei} wei)</KvRow>
        <KvRow label="Data contract">
          {sum.hasData ? `${shortAddr(sum.data, 18, 8)} (${(sum.data.length - 2) / 2} byte)` : 'Tidak ada (transfer biasa)'}
        </KvRow>
        {sum.hasData ? (
          <p className="warn-text">
            Transaksi ini memanggil contract. Pastikan dApp dan tujuannya kamu
            percaya; data contract bisa berupa transfer/approval token.
          </p>
        ) : null}
      </>
    ) : <p className="error">Parameter transaksi tidak terbaca.</p>;
  }

  const nativeSymbol =
    network === 'bnb' ? 'BNB' : network === 'polygon' ? 'POL' : 'ETH';
  const localAssessment = (() => {
    if (request.method === 'personal_sign') {
      const parts = personalSignParts(request.params);
      return analyzePersonalSign(parts?.message ?? '');
    }
    if (request.method === 'eth_signTypedData_v4') {
      const params = Array.isArray(request.params) ? request.params : [];
      return analyzeTypedData(params[1] ?? null);
    }
    if (request.method === 'eth_sendTransaction') {
      const sum = summarizeWcTransaction(request.params);
      const txRaw = Array.isArray(request.params) ? request.params[0] : request.params;
      const from =
        txRaw && typeof txRaw === 'object' && typeof (txRaw as { from?: unknown }).from === 'string'
          ? ((txRaw as { from: string }).from)
          : null;
      return analyzeCalldata({
        to: sum?.to ?? null,
        data: sum?.data ?? '0x',
        valueWei: sum?.valueWei ?? null,
        nativeSymbol,
        userAddress: from,
      });
    }
    return analyzeCalldata({ data: '0x' });
  })();
  const assessment = mergeGuard(backendGuard, localAssessment);
  const hasUnlimited = assessment.findings.some(
    (f) => f.code === 'unlimited_approve' || f.code === 'unlimited_permit',
  );

  const act = async (kind: 'approve' | 'reject') => {
    setBusy(kind); setError('');
    try {
      if (kind === 'approve') await onApprove(request, password, { guardAcknowledged: guardAcksSatisfied(assessment, guardAcks), peerUrl });
      else await onReject(request);
      setPassword('');
    } catch (e) {
      setError(errText(e));
    } finally {
      setBusy('');
    }
  };

  return (
    <div className="modal-overlay" role="dialog" aria-modal="true"
      aria-label="Permintaan WalletConnect">
      <div className="modal-card">
        <h2 className="modal-title">Permintaan dari dApp</h2>
        <KvRow label="Metode"><span className="mono">{request.method}</span></KvRow>
        <KvRow label="Jaringan">{chainLabel(request.chainId)}</KvRow>
        {!supported ? (
          <Warning>
            {network === null
              ? `Jaringan ${request.chainId} tidak didukung NEXORA Wallet. Permintaan ini hanya bisa ditolak.`
              : `Metode ${request.method} tidak didukung. Permintaan ini hanya bisa ditolak.`}
          </Warning>
        ) : (
          <>
            <SigningGuardPanel
              assessment={assessment}
              acks={guardAcks}
              onAckChange={(text, checked) =>
                setGuardAcks((prev) => ({ ...prev, [text]: checked }))}
              domain={peerUrl || undefined}
              peerName={request.peerName}
              isNewSession={isNewSession}
              showSessionExit
            />
            {hasUnlimited && !assessment.blocked ? (
              <p className="warn-text small-text">
                Jalan aman untuk unlimited approve: <strong>Tolak Permintaan</strong>{' '}
                di bawah, lalu di dApp pilih approval sejumlah persis kebutuhan
                transaksi bila tersedia. Aplikasi tidak bisa mengubah jumlah
                approval yang diminta dApp dari layar ini. Bila tetap menyetujui,
                approval tercatat dan bisa dicabut di menu Aset → Approval Token.
              </p>
            ) : null}
            {detail}
          </>
        )}
        {supported ? (
          <>
            <label className="field">
              <span>Kata sandi vault untuk menandatangani</span>
              <input type="password" autoComplete="current-password" value={password}
                onChange={(e) => setPassword(e.target.value)} />
            </label>
            <p className="muted small-text">
              Tidak ada tanda tangan otomatis: tanpa kata sandi dan ketukan
              Setujui darimu, dApp tidak mendapat apa pun.
            </p>
          </>
        ) : null}
        {error ? <p className="error">{error}</p> : null}
        <div className="btn-row">
          {supported && !assessment.blocked ? (
            <button type="button" className="btn primary"
              disabled={!!busy || !password || !guardAcksSatisfied(assessment, guardAcks)}
              onClick={() => void act('approve')}>
              {busy === 'approve' ? 'Menandatangani…' : 'Setujui & Tandatangani'}
            </button>
          ) : null}
          <button type="button" className="btn danger" disabled={!!busy}
            onClick={() => void act('reject')}>
            {busy === 'reject' ? 'Menolak…' : 'Tolak Permintaan'}
          </button>
        </div>
      </div>
    </div>
  );
}
