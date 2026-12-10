'use client';

// The landing page's feature-request form. It posts to Floor's API: on Floor's own host the
// path alone, elsewhere (the landing page on Vercel) Floor's address, which lets any site send
// this request.
import { useState } from 'react';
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

export function FeatureRequest() {
  const [form, setForm] = useState({ title: '', detail: '', email: '', name: '', website: '' });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [sent, setSent] = useState(false);

  const set = (k: keyof typeof form) => (e: React.ChangeEvent<HTMLInputElement | HTMLTextAreaElement>) =>
    setForm({ ...form, [k]: e.target.value });

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setError(null);
    if (!form.title.trim() || !form.email.trim()) {
      setError('Add what you’d like Floor to do and your email.');
      return;
    }
    setBusy(true);
    try {
      const r = await fetch(api('/v1/feature-requests'), {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify(form),
      });
      if (!r.ok) {
        const j = (await r.json().catch(() => null)) as { error?: { message?: string } } | null;
        const msg = j?.error?.message ?? 'That didn’t go through. Try again in a minute.';
        setError(msg.charAt(0).toUpperCase() + msg.slice(1) + (/[.?!]$/.test(msg) ? '' : '.'));
        // The form stays filled in: bring the error where they can see it.
        requestAnimationFrame(() => document.getElementById('f-feature-error')?.scrollIntoView({ block: 'center' }));
        return;
      }
      setSent(true);
    } catch {
      setError('Floor couldn’t be reached. Check your connection and try again.');
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="f-access" id="features" aria-labelledby="f-feature-h">
      <div className="f-access-grid">
        <div className="f-access-pitch">
          <span className="f-eyebrow">Feature requests</span>
          <h2 id="f-feature-h" className="f-h2">
            Missing something? <span>Ask for it.</span>
          </h2>
          <p className="f-sub">
            Tell us what Floor should do. Every request is read by the people who build it, and we reply
            to the email you leave.
          </p>
        </div>
        {sent ? (
          <div className="f-access-card f-access-done" role="status">
            <span className="f-access-tick" aria-hidden="true">
              <svg viewBox="0 0 20 20" width="20" height="20">
                <path d="M5 10.5l3.2 3.2L15 7" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
              </svg>
            </span>
            <h3>Thanks - we have it.</h3>
            <p>We’ll reply to {form.email.trim()} with what we decide.</p>
          </div>
        ) : (
          <form className="f-access-card" onSubmit={submit} noValidate>
            <div className="f-access-row">
              <label className="f-field">
                <span>
                  Your name <em>optional</em>
                </span>
                <input value={form.name} onChange={set('name')} autoComplete="name" maxLength={100} placeholder="Ada Lovelace" />
              </label>
              <label className="f-field">
                <span>Work email</span>
                <input type="email" value={form.email} onChange={set('email')} autoComplete="email" required placeholder="ada@company.com" />
              </label>
            </div>
            <label className="f-field">
              <span>What should Floor do?</span>
              <input value={form.title} onChange={set('title')} required maxLength={200} placeholder="One line: the feature" />
            </label>
            <label className="f-field">
              <span>
                More detail <em>optional</em>
              </span>
              <textarea
                value={form.detail}
                onChange={set('detail')}
                rows={3}
                maxLength={2000}
                placeholder="What you’d use it for, and how it should work."
              />
            </label>
            {/* Only bots fill this in. */}
            <label className="f-hp" aria-hidden="true">
              Website
              <input tabIndex={-1} autoComplete="off" value={form.website} onChange={set('website')} />
            </label>
            {error ? (
              <p className="f-access-error" id="f-feature-error" role="alert">
                {error}
              </p>
            ) : null}
            <button className="f-btn f-btn-pri f-access-submit" type="submit" disabled={busy}>
              {busy ? 'Sending…' : 'Send the request'}
            </button>
          </form>
        )}
      </div>
    </section>
  );
}
