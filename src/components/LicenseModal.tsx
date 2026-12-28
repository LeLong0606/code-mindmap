import { useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { KeyRound, ShieldCheck, X } from 'lucide-react';
import type { LicenseStatusPayload } from '../types.ts';

type LicenseModalProps = {
  open: boolean;
  status: LicenseStatusPayload | null;
  onClose: () => void;
  onUpdated: (next: LicenseStatusPayload) => void;
};

export function LicenseModal({ open, status, onClose, onUpdated }: LicenseModalProps) {
  const [token, setToken] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  if (!open) return null;

  const handleActivate = async () => {
    setError(null);
    setSubmitting(true);
    try {
      const next = await invoke<LicenseStatusPayload>('activate_license_key_cmd', { token });
      onUpdated(next);
      setToken('');
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/55"
      onClick={onClose}
    >
      <div
        className="w-full max-w-md rounded-2xl border p-5 shadow-2xl"
        style={{ background: 'var(--bg-surface)', borderColor: 'var(--border-strong)' }}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <KeyRound className="h-4 w-4" style={{ color: 'var(--accent)' }} />
            <h2 className="text-sm font-semibold" style={{ color: 'var(--text-primary)' }}>
              Code MindMap License (Offline Ed25519)
            </h2>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="rounded-md p-1 transition hover:bg-[var(--bg-pill-hover)]"
            style={{ color: 'var(--text-muted)' }}
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {status && (
          <div
            className="mt-3 rounded-xl border p-3 text-xs"
            style={{ background: 'var(--bg-canvas)', borderColor: 'var(--border-subtle)' }}
          >
            <div className="flex items-center justify-between">
              <span className="font-semibold uppercase" style={{ color: 'var(--accent)' }}>
                Tier: {status.tier}
              </span>
              <span className="inline-flex items-center gap-1" style={{ color: '#4ADE80' }}>
                <ShieldCheck className="h-3.5 w-3.5" />
                {status.perpetualFallbackActive ? 'Perpetual Fallback' : status.valid ? 'Verified' : 'Limited'}
              </span>
            </div>
            <p className="mt-1" style={{ color: 'var(--text-secondary)' }}>
              {status.message}
            </p>
            {status.customer && (
              <p className="mt-0.5 text-[11px]" style={{ color: 'var(--text-muted)' }}>
                Licensed to: {status.customer}
              </p>
            )}
          </div>
        )}

        <label
          className="mt-4 block text-[11px] font-medium"
          style={{ color: 'var(--text-secondary)' }}
        >
          Paste offline `.lic` Ed25519 token (Polar.sh / Keygen):
        </label>
        <textarea
          rows={3}
          value={token}
          onChange={(e) => setToken(e.target.value)}
          placeholder="eyJjdXN0b21lciI6..."
          className="font-mono-code mt-1.5 w-full rounded-lg border px-3 py-2 text-xs outline-none focus:border-[var(--accent)]"
          style={{
            background: 'var(--bg-canvas)',
            borderColor: 'var(--border-subtle)',
            color: 'var(--text-primary)',
          }}
        />
        {error && <p className="mt-1.5 text-xs text-red-400">{error}</p>}

        <div className="mt-4 flex justify-end gap-2">
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg border px-3 py-1.5 text-xs"
            style={{ borderColor: 'var(--border-subtle)', color: 'var(--text-secondary)' }}
          >
            Close
          </button>
          <button
            type="button"
            disabled={submitting || !token.trim()}
            onClick={() => void handleActivate()}
            className="rounded-lg px-3.5 py-1.5 text-xs font-semibold text-white disabled:opacity-50"
            style={{ background: 'var(--accent)' }}
          >
            {submitting ? 'Verifying…' : 'Activate Offline Key'}
          </button>
        </div>
      </div>
    </div>
  );
}
