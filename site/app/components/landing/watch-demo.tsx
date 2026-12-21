'use client';

import { ArrowUpRight, CirclePlay, X } from 'lucide-react';
import { useRef, useState } from 'react';
import { FloorLogo } from '@/components/logo';
import './watch-demo.css';

const film = '/demo/floor-fleet.mp4';

export function WatchDemo() {
  const dialog = useRef<HTMLDialogElement>(null);
  const [open, setOpen] = useState(false);
  const [failed, setFailed] = useState(false);

  return (
    <>
      <button
        className="f-watch"
        type="button"
        aria-haspopup="dialog"
        onClick={() => {
          dialog.current?.showModal();
          setOpen(true);
        }}
      >
        <CirclePlay size={18} aria-hidden="true" />
        Watch demo
      </button>
      <dialog
        className="f-film"
        ref={dialog}
        aria-label="Floor IoT fleet demo"
        onClick={(event) => {
          if (event.target === event.currentTarget) event.currentTarget.close();
        }}
        onClose={() => {
          setOpen(false);
          setFailed(false);
        }}
      >
        <div className="f-film-frame">
          <div className="f-film-head">
            <FloorLogo />
            <span>IoT fleet demo</span>
            <button
              className="f-icon"
              type="button"
              aria-label="Close demo"
              onClick={() => dialog.current?.close()}
            >
              <X size={20} />
            </button>
          </div>
          {open && !failed && (
            <video
              playsInline
              controls
              autoPlay
              src={film}
              poster="/demo/floor-fleet.webp"
              aria-label="Build a refrigerated fleet tracker with Floor"
              onError={() => setFailed(true)}
            >
              <track kind="captions" src="/demo/floor-fleet.vtt" srcLang="en" label="English" />
            </video>
          )}
          {failed && (
            <div className="f-film-error" role="alert">
              <span>The video couldn’t load.</span>
              <button className="f-btn f-btn-sec" type="button" onClick={() => setFailed(false)}>
                Try again
              </button>
            </div>
          )}
          <div className="f-film-foot">
            <span>
              <a
                href="https://www.scottbuckley.com.au/library/signal-to-noise/"
                target="_blank"
                rel="noreferrer"
              >
                <span className="f-film-credit-label">Music by&nbsp;</span>Scott Buckley
              </a>
              {' · '}
              <a
                href="https://creativecommons.org/licenses/by/4.0/"
                target="_blank"
                rel="noreferrer"
              >
                CC BY 4.0
              </a>
            </span>
            <a href={film} target="_blank" rel="noreferrer">
              Open video <ArrowUpRight size={14} />
            </a>
          </div>
        </div>
      </dialog>
    </>
  );
}
