'use client';

import { useEffect, useRef, useState } from 'react';
import { ArrowUpRight, BookOpen, ChevronDown, Code, Plug, Terminal } from 'lucide-react';
import { services } from './data';
import './product-menus.css';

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

type ActiveMenu = { name: string; hovered: boolean };

export function ProductMenus() {
  const [active, setActive] = useState<ActiveMenu | null>(null);
  const leaveTimer = useRef<number | undefined>(undefined);
  const current = active?.name;

  function cancelLeave() {
    window.clearTimeout(leaveTimer.current);
  }

  function dismiss() {
    cancelLeave();
    setActive(null);
  }

  useEffect(() => {
    if (!current) return;
    const trigger = document.getElementById('trigger-' + current);
    const dropdown = trigger?.parentElement;
    const outside = (e: Event) => {
      // Collapsing on pointerdown moves the next link out from under a tap
      // in the stacked mobile navigation. Let that click finish first.
      if (e.type === 'click' && (e.target as Element).closest('.f-menus')) return;
      if (e.type === 'focusin' && !(e.target as Element).matches(':focus-visible')) return;
      if (!dropdown?.contains(e.target as Node)) dismiss();
    };
    const escape = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      // Close only the submenu on the first Escape in the mobile drawer.
      e.stopPropagation();
      if (dropdown?.contains(document.activeElement)) trigger?.focus();
      dismiss();
    };
    const wide = matchMedia('(min-width: 941px)');
    wide.addEventListener('change', dismiss);
    document.addEventListener('click', outside);
    document.addEventListener('focusin', outside);
    document.addEventListener('keydown', escape, true);
    return () => {
      cancelLeave();
      wide.removeEventListener('change', dismiss);
      document.removeEventListener('click', outside);
      document.removeEventListener('focusin', outside);
      document.removeEventListener('keydown', escape, true);
    };
  }, [current]);

  return (
    <div className="f-menus">
      {Object.entries(menus).map(([name, items]) => (
        <div
          className="f-dropdown"
          key={name}
          onPointerEnter={(event) => {
            if (event.pointerType !== 'mouse' || !matchMedia('(min-width: 941px)').matches) return;
            cancelLeave();
            if (current !== name) setActive({ name, hovered: true });
          }}
          onPointerLeave={(event) => {
            if (
              event.pointerType !== 'mouse' ||
              current !== name ||
              !matchMedia('(min-width: 941px)').matches
            )
              return;
            const dropdown = event.currentTarget;
            cancelLeave();
            leaveTimer.current = window.setTimeout(() => {
              if (!dropdown.querySelector('a:focus')) dismiss();
            }, 150);
          }}
        >
          <button
            id={'trigger-' + name}
            type="button"
            aria-expanded={current === name}
            aria-controls={'links-' + name}
            onClick={() => {
              cancelLeave();
              // A mouse click normally follows pointerenter. Keep the first click open.
              setActive(current === name && !active?.hovered ? null : { name, hovered: false });
            }}
          >
            {name}
            <ChevronDown size={14} />
          </button>
          <div className="f-pop" id={'links-' + name} hidden={current !== name} onClick={dismiss}>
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
    </div>
  );
}
