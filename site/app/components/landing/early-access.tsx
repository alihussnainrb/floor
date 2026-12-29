'use client';

import { useEffect, useState } from 'react';
import type * as React from 'react';

import { api } from './api';
import { SIGN_IN } from './data';

const DEVICES = [
  ['unknown', 'Not sure yet'],
  ['under_100', 'Under 100'],
  ['100_500', '100 to 500'],
  ['500_2000', '500 to 2,000'],
  ['over_2000', 'Over 2,000'],
] as const;

type Mode = 'closed' | 'early_access' | 'open';

export function EarlyAccess() {
  const [mode, setMode] = useState<Mode | 'loading' | 'offline'>('loading');
  const [form, setForm] = useState({
    name: '',
    email: '',
    company: '',
    devices: 'unknown',
    building: '',
    heard: '',
    website: '',
  });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [sent, setSent] = useState<{ name: string; email: string } | null>(null);

  useEffect(() => {
    fetch(api('/v1/early-access/status'), { signal: AbortSignal.timeout(12000) })
      .then((r) => (r.ok ? r.json() : { mode: r.status === 404 ? 'closed' : 'offline' }))
      .then(({ mode }) => setMode(['early_access', 'open', 'closed'].includes(mode) ? mode : 'offline'))
      .catch(() => setMode('offline'));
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
        // The form stays filled in: bring the error where they can see it.
        requestAnimationFrame(() =>
          document.getElementById('f-access-error')?.scrollIntoView({ block: 'center' }),
        );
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

  const accepting = mode === 'open' || mode === 'early_access';
  return (
    <section className="f-access" id="start" aria-labelledby="f-access-h">
      <div className="f-access-grid">
        <div className="f-access-pitch">
          <span className="f-eyebrow">Hosted Floor</span>
          <h1 id="f-access-h" className="f-h2">
            Start your <em>next project.</em>
          </h1>
          <p className="f-sub">
            {!accepting
              ? 'Connect your devices, and run the backend and database behind them in one place.'
              : mode === 'open'
                ? 'Tell us what you’re building and we’ll send a sign-up link to your inbox.'
                : 'We’re inviting teams to hosted Floor in batches. Tell us about your project and we’ll email you a sign-up link when you’re approved.'}
          </p>
          <p className="f-access-fine">
            Already have an account? <a href={SIGN_IN}>Sign in</a>
          </p>
        </div>
        {!accepting ? (
          <div className="f-access-card f-access-done" role="status">
            {mode === 'loading' ? (
              'Checking availability…'
            ) : (
              <>
                <h2>
                  {mode === 'closed' ? 'Sign-ups are closed for now.' : 'We couldn’t check availability.'}
                </h2>
                {mode === 'offline' && <a href="/early-access">Try again</a>}
                <p>
                  Explore the <a href="/docs">documentation</a> or{' '}
                  <a href="/docs/ship/self-host">run Floor on your own server</a>.
                </p>
              </>
            )}
          </div>
        ) : sent ? (
          <div className="f-access-card f-access-done" role="status">
            <span className="f-access-tick" aria-hidden="true">
              <svg viewBox="0 0 20 20" width="20" height="20">
                <path
                  d="M5 10.5l3.2 3.2L15 7"
                  fill="none"
                  stroke="currentColor"
                  strokeWidth="1.8"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                />
              </svg>
            </span>
            <h2>
              Thanks, {sent.name}. {mode === 'open' ? 'Check your email.' : 'You’re on the list.'}
            </h2>
            <p>
              {mode === 'open'
                ? `We sent a link to ${sent.email} to set up your team.`
                : `When you’re approved, ${sent.email} gets a link to set up your team.`}
            </p>
            <p className="f-access-fine">
              Asked already? Sending again with the same email just updates your request.
            </p>
          </div>
        ) : (
          <form className="f-access-card" onSubmit={submit}>
            <div className="f-access-row">
              <label className="f-field">
                <span>Your name</span>
                <input
                  value={form.name}
                  onChange={set('name')}
                  autoComplete="name"
                  required
                  maxLength={100}
                  placeholder="Ada Lovelace"
                />
              </label>
              <label className="f-field">
                <span>Work email</span>
                <input
                  type="email"
                  value={form.email}
                  onChange={set('email')}
                  autoComplete="email"
                  required
                  placeholder="ada@company.com"
                />
              </label>
            </div>
            <label className="f-field">
              <span>
                Company or team <em>optional</em>
              </span>
              <input
                value={form.company}
                onChange={set('company')}
                autoComplete="organization"
                placeholder="Or “just me”"
                maxLength={100}
              />
            </label>
            <label className="f-field">
              <span>What are you building?</span>
              <textarea
                value={form.building}
                onChange={set('building')}
                rows={3}
                required
                maxLength={2000}
                placeholder="A team workspace, an AI assistant, a new app…"
              />
            </label>
            <label className="f-field">
              <span>
                How did you hear about Floor? <em>optional</em>
              </span>
              <input value={form.heard} onChange={set('heard')} maxLength={200} />
            </label>
            <details className="f-optional">
              <summary>
                Does your project include devices? <em>optional</em>
              </summary>
              <div className="f-field">
                <span id="f-access-devices">Devices in the first year</span>
                <div className="f-pick" role="radiogroup" aria-labelledby="f-access-devices">
                  {DEVICES.map(([value, label], i) => (
                    <button
                      key={value}
                      type="button"
                      role="radio"
                      aria-checked={form.devices === value}
                      tabIndex={form.devices === value ? 0 : -1}
                      onKeyDown={(event) => {
                        const key = event.key;
                        const delta =
                          key === 'ArrowLeft' || key === 'ArrowUp'
                            ? -1
                            : key === 'ArrowRight' || key === 'ArrowDown'
                              ? 1
                              : 0;
                        if (!delta) return;
                        event.preventDefault();
                        const next = (i + delta + DEVICES.length) % DEVICES.length;
                        setForm({ ...form, devices: DEVICES[next][0] });
                        event.currentTarget.parentElement?.querySelectorAll('button')[next].focus();
                      }}
                      onClick={() => setForm({ ...form, devices: value })}
                    >
                      {label}
                    </button>
                  ))}
                </div>
              </div>
            </details>
            {/* Only bots fill this in. */}
            <label className="f-hp" aria-hidden="true">
              Website
              <input tabIndex={-1} autoComplete="off" value={form.website} onChange={set('website')} />
            </label>
            {error ? (
              <p className="f-access-error" id="f-access-error" role="alert">
                {error}
              </p>
            ) : null}
            <button className="f-btn f-btn-pri f-access-submit" type="submit" disabled={busy}>
              {busy ? 'Sending…' : mode === 'open' ? 'Get started' : 'Request early access'}
            </button>
          </form>
        )}
      </div>
    </section>
  );
}
