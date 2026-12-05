'use client';

import { useEffect, useState } from 'react';
import { FOR_AI, GROUPS, LEARN, RUN_IT, SIGN_IN, START, TOOLS, type Product } from './data';
import { Icon, Mark } from './icons';

function Item({ p, onClick }: { p: Product; onClick?: () => void }) {
  return (
    <a className="f-mi" href={p.href} onClick={onClick}>
      <span className="f-mi-ic">
        <Icon name={p.icon} size={17} />
      </span>
      <span>
        <b>{p.name}</b>
        <small>{p.desc}</small>
      </span>
    </a>
  );
}

function ProductsMenu() {
  return (
    <div className="f-menu f-menu-wide">
      <div className="f-menu-in">
        <div className="f-mcols">
          {GROUPS.map((g) => (
            <div className="f-mcol" key={g.name}>
              <p className="f-mlabel">{g.name}</p>
              {g.products.map((p) => (
                <Item key={p.name} p={p} />
              ))}
              {g.name === 'Reach' && (
                <>
                  <p className="f-mlabel" style={{ marginTop: 14 }}>
                    For AI tools
                  </p>
                  {FOR_AI.map((p) => (
                    <Item key={p.name} p={p} />
                  ))}
                </>
              )}
            </div>
          ))}
        </div>
        <div className="f-mside">
          <p className="f-mlabel">New</p>
          <a className="f-mnew" href="#changelog">
            <span className="f-mnew-vis">
              <svg viewBox="0 0 220 64" aria-hidden="true">
                <polyline fill="none" stroke="#4CC38A" strokeWidth="2" points="0,56 28,54 50,18 84,12 124,11 150,14 168,44 196,44 220,56" />
                <polyline fill="none" stroke="#F04438" strokeWidth="2" points="168,44 176,52 220,52" opacity=".9" />
                <circle cx="176" cy="52" r="3.5" fill="#F04438" />
              </svg>
            </span>
            <b>Device types, telemetry and rules</b>
            <small>Dec 5 · Say what each model reports; Floor checks every reading and acts per device.</small>
          </a>
          <p className="f-mlabel" style={{ marginTop: 22 }}>
            Run it
          </p>
          {RUN_IT.map((p) => (
            <Item key={p.name} p={p} />
          ))}
        </div>
      </div>
    </div>
  );
}

function DevelopersMenu() {
  return (
    <div className="f-menu f-menu-dev">
      <div className="f-menu-in">
        <div className="f-mcol">
          <p className="f-mlabel">Learn</p>
          {LEARN.map((p) => (
            <Item key={p.name} p={p} />
          ))}
        </div>
        <div className="f-mcol">
          <p className="f-mlabel">Tools</p>
          {TOOLS.map((p) => (
            <Item key={p.name} p={p} />
          ))}
        </div>
      </div>
    </div>
  );
}

/** The phone's menu: the same pages, as a full-screen list. */
function Drawer({ onClose }: { onClose: () => void }) {
  const [open, setOpen] = useState<'products' | 'developers' | null>('products');
  const [group, setGroup] = useState(GROUPS[0].name);
  const shown = GROUPS.find((g) => g.name === group) ?? GROUPS[0];

  useEffect(() => {
    const key = (e: KeyboardEvent) => e.key === 'Escape' && onClose();
    document.addEventListener('keydown', key);
    document.documentElement.style.overflow = 'hidden';
    return () => {
      document.removeEventListener('keydown', key);
      document.documentElement.style.overflow = '';
    };
  }, [onClose]);

  return (
    <div className="f-drawer" role="dialog" aria-modal="true" aria-label="Menu">
      <div className="f-drawer-top">
        <a className="f-brand" href="#top" onClick={onClose}>
          <Mark size={22} />
          floor
        </a>
        <span className="f-sp" />
        <button className="f-burger" type="button" aria-label="Close the menu" onClick={onClose} autoFocus>
          <Icon name="close" size={18} stroke={1.8} />
        </button>
      </div>
      <nav aria-label="Pages">
        <div className="f-acc">
          <button
            className="f-acc-h"
            type="button"
            aria-expanded={open === 'products'}
            onClick={() => setOpen(open === 'products' ? null : 'products')}
          >
            Products
            <Icon name="down" size={18} stroke={2} />
          </button>
          {open === 'products' && (
            <div className="f-acc-body">
              <div className="f-acc-groups">
                {GROUPS.map((g) => (
                  <button key={g.name} type="button" aria-pressed={g.name === group} onClick={() => setGroup(g.name)}>
                    {g.name} · {g.products.length}
                  </button>
                ))}
              </div>
              {shown.products.map((p) => (
                <Item key={p.name} p={p} onClick={onClose} />
              ))}
            </div>
          )}
        </div>
        <div className="f-acc">
          <button
            className="f-acc-h"
            type="button"
            aria-expanded={open === 'developers'}
            onClick={() => setOpen(open === 'developers' ? null : 'developers')}
          >
            Developers
            <Icon name="down" size={18} stroke={2} />
          </button>
          {open === 'developers' && (
            <div className="f-acc-body">
              {[...LEARN, ...TOOLS].map((p) => (
                <Item key={p.name + p.href} p={p} onClick={onClose} />
              ))}
            </div>
          )}
        </div>
        <div className="f-acc">
          <a className="f-acc-h" href="/docs">
            Docs
          </a>
        </div>
        <div className="f-acc">
          <a className="f-acc-h" href="#changelog" onClick={onClose}>
            Changelog
          </a>
        </div>
        <div className="f-acc">
          <a className="f-acc-h" href="/docs/ship/self-host">
            Self-host
          </a>
        </div>
      </nav>
      <div className="f-drawer-foot">
        <a className="f-btn f-btn-out" href={SIGN_IN}>
          Sign in
        </a>
        <a className="f-btn f-btn-pri" href={START}>
          Request early access
        </a>
      </div>
    </div>
  );
}

/** The capsule bar: Products and Developers open their menus on hover or focus. */
export function Nav() {
  const [drawer, setDrawer] = useState(false);
  return (
    <header className="f-nav">
      <div className="f-nav-in">
        <a className="f-brand" href="#top">
          <Mark size={24} />
          floor
        </a>
        <nav className="f-links" aria-label="Pages">
          <div className="f-dd f-dd-products">
            <button className="f-dd-btn" type="button" aria-haspopup="true">
              Products
              <Icon name="down" size={14} stroke={2} />
            </button>
            <ProductsMenu />
          </div>
          <div className="f-dd f-dd-dev">
            <button className="f-dd-btn" type="button" aria-haspopup="true">
              Developers
              <Icon name="down" size={14} stroke={2} />
            </button>
            <DevelopersMenu />
          </div>
          <a href="/docs">Docs</a>
          <a href="#changelog">Changelog</a>
          <a href="/docs/ship/self-host">Self-host</a>
        </nav>
        <span className="f-sp" />
        <a className="f-signin" href={SIGN_IN}>
          Sign in
        </a>
        <a className="f-btn f-btn-pri f-btn-sm" href={START}>
          Request early access
        </a>
        <button className="f-burger" type="button" aria-label="Open the menu" onClick={() => setDrawer(true)}>
          <Icon name="menu" size={18} stroke={1.8} />
        </button>
      </div>
      {drawer && <Drawer onClose={() => setDrawer(false)} />}
    </header>
  );
}
