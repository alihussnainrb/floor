'use client';

import { useEffect, useRef, useState } from 'react';
import { useTheme } from 'fumadocs-ui/provider/base';
import { ArrowUpRight, BookOpen, ChevronDown, Code, Menu, Moon, Plug, Sun, Terminal, X } from 'lucide-react';
import { FloorLogo } from '@/components/logo';
import { REPO, SIGN_IN, START, services } from './data';

const menus = {
  Platform: services,
  Developers: [
    {
      icon: BookOpen,
      name: 'Quickstart',
      desc: 'Build your first backend',
      href: '/docs/start/first-backend',
    },
    { icon: Terminal, name: 'CLI', desc: 'Install and run Floor', href: '/docs/start/install' },
    { icon: Code, name: 'Rust reference', desc: 'Types and handlers', href: '/docs/reference/crate' },
    { icon: Plug, name: 'MCP server', desc: 'Connect your AI tools', href: '/docs/build/mcp' },
  ],
};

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
  const [menu, setMenu] = useState('');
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
    setMenu('');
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
      data-solid={scroll || open || !!menu}
      onClick={(event) => {
        if ((event.target as Element).closest('a')) close();
      }}
      onKeyDown={(event) => {
        if (event.key !== 'Escape') return;
        if (menu) {
          document.getElementById('trigger-' + menu)?.focus();
          setMenu('');
        } else if (open) {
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
          {Object.entries(menus).map(([name, items]) => (
            <div className="f-dropdown" key={name}>
              <button
                id={'trigger-' + name}
                type="button"
                aria-expanded={menu === name}
                aria-controls={'links-' + name}
                onClick={() => setMenu(menu === name ? '' : name)}
              >
                {name}
                <ChevronDown size={14} />
              </button>
              <div className="f-pop" id={'links-' + name} hidden={menu !== name}>
                {items.map(({ name, icon: Icon, desc, href }) => (
                  <a key={name} href={href}>
                    <Icon size={19} />
                    <span>
                      {name}
                      <small>{desc}</small>
                    </span>
                  </a>
                ))}
                <a className="f-pop-all" href={name === 'Platform' ? '/#platform' : '/#developers'}>
                  {name === 'Platform' ? 'Explore the platform' : 'See code examples'}
                  <ArrowUpRight size={15} />
                </a>
              </div>
            </div>
          ))}
          <a href="/docs">Docs</a>
          <a href="/changelog">Changelog</a>
          <a href={REPO}>
            GitHub <ArrowUpRight size={14} />
          </a>
          <a className="f-mobile-login" href={SIGN_IN}>
            Sign in <ArrowUpRight size={14} />
          </a>
        </nav>
      </div>
    </header>
  );
}
