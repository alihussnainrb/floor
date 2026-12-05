'use client';

// The landing page's request form (design: X-Landing-Access). It posts to Floor's API: on Floor's
// own host the path alone, elsewhere (the landing page on Vercel) Floor's address, which lets any
// site send these two requests.
import { useEffect, useState } from 'react';
import type * as React from 'react';

import { FLOOR_ORIGIN } from './data';

function api(path: string) {
  const { hostname, port } = window.location;
  if (hostname === 'localhost' || hostname === '127.0.0.1') {
    // `next dev` beside a local floord.
    return port === '8080' ? path : `http://127.0.0.1:8080${path}`;
  }
  return hostname === new URL(FLOOR_ORIGIN).hostname ? path : `${FLOOR_ORIGIN}${path}`;
}

const DEVICES = [
  ['unknown', 'Not sure yet'],
  ['under_100', 'Under 100'],
  ['100_500', '100 to 500'],
  ['500_2000', '500 to 2,000'],
  ['over_2000', 'Over 2,000'],
] as const;

type Mode = 'closed' | 'early_access' | 'open';

export function EarlyAccess() {
  const [mode, setMode] = useState<Mode>('early_access');
  const [form, setForm] = useState({ name: '', email: '', company: '', devices: 'unknown', building: '', heard: '', website: '' });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [sent, setSent] = useState<{ name: string; email: string } | null>(null);

  useEffect(() => {
    fetch(api('/v1/early-access/status'))
      .then((r) => (r.ok ? r.json() : null))
      .then((j: { mode?: Mode } | null) => j?.mode && setMode(j.mode))
      .catch(() => {});
  }, []);

  const set = (k: keyof typeof form) => (e: React.ChangeEvent<HTMLInputElement | HTMLTextAreaElement>) =>
    setForm({ ...form, [k]: e.target.value });

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setError(null);
    if (!form.name.trim() || !form.email.trim() || !form.building.trim()) {
      setError('Add your name, your work email and what you’re building.');
      return;
    }
    setBusy(true);
    try {
      const r = await fetch(api('/v1/early-access'), {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify(form),
      });
      if (!r.ok) {
        const j = (await r.json().catch(() => null)) as { error?: { message?: string } } | null;
        const msg = j?.error?.message ?? 'That didn’t go through. Try again in a minute.';
        setError(msg.charAt(0).toUpperCase() + msg.slice(1) + (/[.?!]$/.test(msg) ? '' : '.'));
        return;
      }
      setSent({ name: form.name.trim().split(/\s+/)[0], email: form.email.trim() });
      // The form gives way to a short note: keep it in view.
      requestAnimationFrame(() => document.getElementById('start')?.scrollIntoView({ block: 'start' }));
    } catch {
      setError('Floor couldn’t be reached. Check your connection and try again.');
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="f-close f-access" id="start" aria-labelledby="f-access-h">
      <span className="f-eyebrow">{mode === 'open' ? 'Open sign-ups' : 'Early access'}</span>
      <h2 id="f-access-h" className="f-h2" style={{ margin: '14px auto 0', maxWidth: 'none' }}>
        Put your product on the floor.
      </h2>
      {sent ? (
        <div className="f-access-card f-access-done" role="status">
          <h3>Thanks, {sent.name}. {mode === 'open' ? 'Check your email.' : 'You’re on the list.'}</h3>
          <p>
            {mode === 'open'
              ? `We sent a link to ${sent.email} to set up your team.`
              : `When you’re approved, ${sent.email} gets a link to set up your team.`}
          </p>
          <p className="f-access-fine">Asked already? Sending again with the same email just updates your request.</p>
        </div>
      ) : mode === 'closed' ? (
        <p className="f-sub" style={{ margin: '20px auto 0', maxWidth: '480px' }}>
          Floor isn’t taking new teams right now. Read the docs in the meantime, or run it on your own server.
        </p>
      ) : (
        <>
          <p className="f-sub" style={{ margin: '20px auto 0', maxWidth: '500px' }}>
            {mode === 'open'
              ? 'Tell us what you’re building and we’ll email you a way in straight away.'
              : 'Floor is opening a few teams at a time. Tell us what you’re building and we’ll email you a way in.'}
          </p>
          <form className="f-access-card" onSubmit={submit} noValidate>
            <div className="f-access-row">
              <label className="f-field">
                <span>Your name</span>
                <input value={form.name} onChange={set('name')} autoComplete="name" required maxLength={100} />
              </label>
              <label className="f-field">
                <span>Work email</span>
                <input type="email" value={form.email} onChange={set('email')} autoComplete="email" required />
              </label>
            </div>
            <label className="f-field">
              <span>Company or team</span>
              <input value={form.company} onChange={set('company')} autoComplete="organization" placeholder="Or “just me”" maxLength={100} />
            </label>
            <div className="f-field">
              <span id="f-access-devices">Devices in the first year</span>
              <div className="f-chips" role="radiogroup" aria-labelledby="f-access-devices">
                {DEVICES.map(([value, label]) => (
                  <button
                    key={value}
                    type="button"
                    role="radio"
                    aria-checked={form.devices === value}
                    className="f-chip"
                    onClick={() => setForm({ ...form, devices: value })}
                  >
                    {label}
                  </button>
                ))}
              </div>
            </div>
            <label className="f-field">
              <span>What are you building?</span>
              <textarea value={form.building} onChange={set('building')} rows={4} required maxLength={2000} placeholder="The product, its devices and how they connect." />
            </label>
            <label className="f-field">
              <span>How did you hear about Floor? (optional)</span>
              <input value={form.heard} onChange={set('heard')} maxLength={200} />
            </label>
            {/* Only bots fill this in. */}
            <label className="f-hp" aria-hidden="true">
              Website
              <input tabIndex={-1} autoComplete="off" value={form.website} onChange={set('website')} />
            </label>
            {error ? (
              <p className="f-access-error" role="alert">
                {error}
              </p>
            ) : null}
            <div className="f-access-foot">
              <p className="f-access-fine">We read every request and reply by email, usually within two working days.</p>
              <button className="f-btn f-btn-pri" type="submit" disabled={busy}>
                {busy ? 'Sending…' : mode === 'open' ? 'Get started' : 'Request early access'}
              </button>
            </div>
          </form>
        </>
      )}
    </section>
  );
}
