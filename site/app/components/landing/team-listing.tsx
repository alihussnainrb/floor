'use client';

import { useRef, useState, type FormEvent } from 'react';
import { ArrowRight, Check, Plus, X } from 'lucide-react';
import { api } from './api';

const permission =
  'I have permission to share our team’s name, logo and project description on the Floor website.';

function teamUrl(value: string) {
  try {
    const url = new URL(/^https?:\/\//i.test(value) ? value : 'https://' + value);
    if (!/^[^.]+(?:\.[^.]+)+$/.test(url.hostname) || url.username || url.password) return null;
    return url.href;
  } catch {
    return null;
  }
}

export function TeamListing() {
  const dialog = useRef<HTMLDialogElement>(null);
  const [sending, setSending] = useState(false);
  const [sent, setSent] = useState(false);
  const [error, setError] = useState('');

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (sending) return;
    const fields = new FormData(event.currentTarget);
    const field = (name: string) => String(fields.get(name) ?? '').trim();
    const team = field('team');
    const site = teamUrl(field('site'));
    if (!team) return setError('Enter your team name.');
    if (!site) return setError('Enter a website such as example.com.');
    if (!field('project')) return setError('Tell us how your team uses Floor.');

    setError('');
    setSending(true);
    try {
      // Route these to the existing private admin inbox. "website" is its spam trap.
      const response = await fetch(api('/v1/feature-requests'), {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({
          title: '[Team listing] ' + team,
          detail: [site, field('project'), field('permission')].join('\n\n'),
          email: field('email'),
          website: field('website'),
        }),
      });
      const result = await response.json().catch(() => null);
      if (response.ok && result?.received) {
        setSent(true);
      } else {
        setError(result?.error?.message || 'We couldn’t send your request. Please try again.');
      }
    } catch {
      setError('Couldn’t reach Floor. Check your connection and try again.');
    } finally {
      setSending(false);
    }
  }

  return (
    <>
      <button
        type="button"
        className="f-btn f-btn-sec"
        aria-haspopup="dialog"
        onClick={() => dialog.current?.showModal()}
      >
        <Plus size={17} /> List your team
      </button>
      <dialog
        className="f-listing"
        ref={dialog}
        aria-labelledby="listing-title"
        onClose={() => {
          setSent(false);
          setError('');
        }}
      >
        <button
          type="button"
          className="f-listing-close"
          aria-label="Close"
          onClick={() => dialog.current?.close()}
        >
          <X size={19} />
        </button>
        {sent ? (
          <div className="f-access-card f-access-done" role="status">
            <span className="f-access-tick">
              <Check size={22} />
            </span>
            <h2 id="listing-title">Request received</h2>
            <p>
              Thanks for sharing your work. We’ll review your team’s details before adding it to the homepage.
            </p>
            <button
              type="button"
              autoFocus
              className="f-btn f-btn-pri"
              onClick={() => dialog.current?.close()}
            >
              Done
            </button>
          </div>
        ) : (
          <form className="f-access-card" onSubmit={submit} aria-busy={sending}>
            <div>
              <h2 id="listing-title">List your team</h2>
              <p>
                Tell us what you’re building. We review every submission before publishing it on the homepage.
              </p>
            </div>
            <div className="f-access-row">
              <label className="f-field">
                Team name
                <input
                  name="team"
                  autoComplete="organization"
                  required
                  maxLength={100}
                  placeholder="Your team"
                />
              </label>
              <label className="f-field">
                Website
                <input
                  name="site"
                  autoComplete="url"
                  inputMode="url"
                  required
                  maxLength={300}
                  placeholder="example.com"
                />
              </label>
            </div>
            <label className="f-field">
              Work email
              <input
                name="email"
                type="email"
                autoComplete="email"
                required
                maxLength={254}
                placeholder="you@example.com"
              />
            </label>
            <label className="f-field">
              How do you use Floor?
              <textarea
                name="project"
                rows={3}
                maxLength={1000}
                required
                placeholder="Tell us about your project and where Floor fits in."
              />
            </label>
            <label className="f-hp" aria-hidden="true">
              Leave this blank
              <input name="website" tabIndex={-1} autoComplete="off" />
            </label>
            <label className="f-listing-consent">
              <input type="checkbox" name="permission" value={permission} required />
              {permission}
            </label>
            {error && (
              <p role="alert" className="f-access-error">
                {error}
              </p>
            )}
            <button className="f-btn f-btn-pri" type="submit" disabled={sending}>
              {sending ? 'Sending…' : 'Submit for review'} <ArrowRight size={16} />
            </button>
          </form>
        )}
      </dialog>
    </>
  );
}
