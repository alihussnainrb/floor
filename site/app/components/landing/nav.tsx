'use client';

import { useEffect, useRef, useState } from 'react';
import { usePathname } from 'next/navigation';
import { useTheme } from 'fumadocs-ui/provider/base';
import { ArrowUpRight, Menu, Moon, Sun, X } from 'lucide-react';
import { FloorLogo } from '@/components/logo';
import { SIGN_IN, START } from './data';
import { ProductMenus } from './product-menus';

const legacy: Record<string, string> = {
  '#start': START,
  '#features': '/feedback',
  '#changelog': '/changelog',
  '#devices': '/docs/services/devices-and-mqtt',
  '#how': '/#platform',
  '#safe': '/#platform',
  '#product': '/#platform',
  '#products': '/#platform',
  '#ways': '/#developers',
};

export function Nav() {
  const pathname = usePathname();
  const [open, setOpen] = useState(false);
  const [scroll, setScroll] = useState(false);
  const { resolvedTheme, setTheme } = useTheme();
  const header = useRef<HTMLElement>(null);
  const toggle = useRef<HTMLButtonElement>(null);

  function toggleTheme() {
    const change = () => setTheme(resolvedTheme === 'dark' ? 'light' : 'dark');
    if (document.startViewTransition && !matchMedia('(prefers-reduced-motion: reduce)').matches) {
      document.startViewTransition(change);
    } else {
      change();
    }
  }

  function close() {
    setOpen(false);
  }

  useEffect(() => {
    const update = () => setScroll(window.scrollY > 20);
    const hash = () => {
      const to = legacy[location.hash];
      if (location.pathname === '/' && to) location.replace(to);
    };
    const outside = (event: Event) => {
      if (!header.current?.contains(event.target as Node)) close();
    };
    const wide = matchMedia('(min-width: 941px)');
    update();
    hash();
    window.addEventListener('hashchange', hash);
    window.addEventListener('scroll', update, { passive: true });
    document.addEventListener('pointerdown', outside);
    document.addEventListener('focusin', outside);
    wide.addEventListener('change', close);
    return () => {
      window.removeEventListener('hashchange', hash);
      window.removeEventListener('scroll', update);
      document.removeEventListener('pointerdown', outside);
      document.removeEventListener('focusin', outside);
      wide.removeEventListener('change', close);
    };
  }, []);

  return (
    <header
      ref={header}
      className="f-header"
      data-solid={scroll || open}
      onClick={(event) => {
        if ((event.target as Element).closest('a')) close();
      }}
      onKeyDown={(event) => {
        if (event.key !== 'Escape') return;
        if (open) {
          toggle.current?.focus();
          close();
        }
      }}
    >
      <div className="f-bar f-wrap">
        <a href="/" aria-label="Floor home">
          <FloorLogo className="f-logo" />
        </a>
        <div className="f-actions">
          <button
            className="f-icon f-theme"
            type="button"
            aria-label="Switch between day and night"
            onClick={toggleTheme}
          >
            <Moon size={18} />
            <Sun size={19} />
          </button>
          <a className="f-login" href={SIGN_IN}>
            Sign in
          </a>
          <a className="f-btn f-btn-pri" href={START}>
            Get started <ArrowUpRight size={16} />
          </a>
          <button
            ref={toggle}
            className="f-icon f-toggle"
            type="button"
            aria-expanded={open}
            aria-controls="site-nav"
            aria-label={open ? 'Close navigation' : 'Open navigation'}
            onClick={() => (open ? close() : setOpen(true))}
          >
            {open ? <X /> : <Menu />}
          </button>
        </div>
        <nav aria-label="Main" id="site-nav" data-open={open}>
          <ProductMenus />
          <a href="/docs">Docs</a>
          <a href="/blog">Blog</a>
          <a href="/changelog">Changelog</a>
          <a href="/#hosting">Hosting</a>
          <a href="/pricing" aria-current={pathname === '/pricing' ? 'page' : undefined}>
            Pricing
          </a>
          <a className="f-mobile-login" href={SIGN_IN}>
            Sign in <ArrowUpRight size={14} />
          </a>
        </nav>
      </div>
    </header>
  );
}
