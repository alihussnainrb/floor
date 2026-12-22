"""Round 5: team and project switching (three directions) and the all projects page."""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from gen_r4 import (  # noqa: E402
    AMBER, FAINT, GREEN, INK, LINE, LOGO, MUTED, OUT, P, ROOT_STYLE, SOFT, TEXT, VIOLET,
    forest, head, ic, light, nav_row, overview_board, pill, sidebar, tail,
)

MARK = LOGO.split('<path d="M147.55')[0]
# The parquet mark alone: the lockup's first two paths, at 18px.
MARK = MARK.replace('width="54.2" height="17" viewBox="6 6 280.47 88"', 'width="18" height="18" viewBox="6 6 88 88"') + '</svg>'

UPDOWN = ic(P['updown'], 13, '#6b7078', 2)
ORANGE = 'linear-gradient(140deg,#f08a4b,#d9622b)'
BLUE = 'linear-gradient(140deg,#5b8def,#3a63c9)'
TEAL = 'linear-gradient(140deg,#35b9a5,#1f8a7a)'
PLUM = 'linear-gradient(140deg,#b06ad9,#8446b0)'
SAND = 'linear-gradient(140deg,#d8b25a,#b08a2e)'
TEAM = 'linear-gradient(140deg,#3d8a55,#2b6a3f)'


def tile(t, g, size=18, r=5, fs=8.5):
    return (f'<span style="width:{size}px;height:{size}px;border-radius:{r}px;background:{g};color:#fff;font-size:{fs}px;font-weight:600;'
            f'display:flex;align-items:center;justify-content:center;flex-shrink:0">{t}</span>')


def plan(text):
    return (f'<span style="height:18px;display:flex;align-items:center;padding:0 6px;border-radius:99px;border:1px solid rgba(255,255,255,.1);'
            f'font-size:10.5px;color:{MUTED};font-weight:500;flex-shrink:0">{text}</span>')


def menu_row(t, g, name, sub, cur=False, extra=''):
    bg = 'rgba(255,255,255,.06)' if cur else 'transparent'
    return (f'<div style="height:34px;display:flex;align-items:center;gap:10px;padding:0 8px;border-radius:7px;background:{bg}">'
            f'{tile(t, g)}<span style="color:{INK if cur else TEXT};white-space:nowrap">{name}</span>'
            f'<span style="color:{FAINT};font-size:11.5px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{sub}</span>'
            f'<span style="margin-left:auto;display:flex;align-items:center;gap:6px">{extra}{ic(P["check"], 13, GREEN, 2) if cur else ""}</span></div>')


def act_row(icon, label, keys=''):
    return (f'<div style="height:32px;display:flex;align-items:center;gap:10px;padding:0 8px;border-radius:7px;color:{SOFT}">'
            f'{ic(P[icon], 14, MUTED)}{label}<span style="margin-left:auto;display:flex;gap:3px">{keys}</span></div>')


def find(ph):
    return (f'<div style="height:40px;display:flex;align-items:center;gap:8px;padding:0 14px;color:{FAINT};border-bottom:1px solid {LINE};margin:-6px -6px 6px">'
            f'{ic(P["search"], 14, FAINT, 1.7)}{ph}<span class="k" style="margin-left:auto">esc</span></div>')


SEP = f'<div style="height:1px;background:{LINE};margin:6px 2px"></div>'


def popover(left, top, width, inner):
    return (f'<div style="position:absolute;left:{left}px;top:{top}px;width:{width}px;border-radius:12px;background:#17181a;'
            f'border:1px solid rgba(255,255,255,.09);box-shadow:0 24px 60px -16px rgba(0,0,0,.8);padding:6px;z-index:5">{inner}</div>')


YARREL = [('SL', ORANGE, 'Street Lights', 'production'), ('WM', BLUE, 'Water Meters', 'production'),
          ('AQ', PLUM, 'Air Quality', 'staging'), ('PK', SAND, 'Parking Sensors', 'production')]
TEAMS = [('YA', TEAM, 'Yarrel', 'Self-hosted · 4 projects', True), ('LT', TEAL, 'Lahore Transit', '2 projects', False),
         ('AH', BLUE, 'Ali Hussnain', 'Personal · 1 project', False)]


def pane(top_left, tabs=True):
    """The overview pane from round 4 without its command menu, with a new top-left."""
    html = overview_board()
    a = html.index('<section aria-label="Overview"')
    b = html.index('<div style="position:absolute;inset:0;background:rgba(4,5,6,.55)"></div>')
    sec = html[a:b]
    old = f'<span style="font-weight:500;color:{INK};font-size:14px;margin-right:10px">Overview</span>'
    assert old in sec
    return sec.replace(old, top_left)


def board(title, side, main, overlay=''):
    return head(title) + f'''<div style="{ROOT_STYLE}">
  {side}
  {main}
  {overlay}
</div>
''' + tail()


# --- A · Vercel: the team at the top of the sidebar, the project in the pane's top bar -------------

def dir_a():
    hd = f'''<div style="height:44px;display:flex;align-items:center;gap:8px;padding:0 6px 0 10px">
      {MARK}<span style="color:#3a3d43;font-size:16px;font-weight:300">/</span>
      <button style="height:30px;flex:1;min-width:0;display:flex;align-items:center;gap:8px;padding:0 6px;border:0;border-radius:7px;background:transparent;color:#eceef0;font-size:13.5px;font-weight:500;cursor:pointer">{tile('YA', TEAM, 20, 6, 9)}Yarrel{plan('Self-hosted')}<span style="margin-left:auto;display:flex">{UPDOWN}</span></button>
    </div>'''
    proj = (f'<button style="height:30px;display:flex;align-items:center;gap:8px;padding:0 8px 0 6px;margin-left:-6px;border:1px solid rgba(255,255,255,.1);'
            f'border-radius:8px;background:rgba(255,255,255,.06);color:{INK};font-size:13.5px;font-weight:500;cursor:pointer">{tile("SL", ORANGE)}Street Lights{UPDOWN}</button>'
            f'<span style="color:#3a3d43;font-size:16px;margin:0 6px">/</span><span style="font-weight:500;color:{INK};font-size:14px;margin-right:10px">Overview</span>')
    items = ''.join(menu_row(t, g, n, e, cur=(n == 'Street Lights')) for t, g, n, e in YARREL)
    menu = popover(250, 54, 320, find('Find a project…') +
                   f'<div style="height:24px;display:flex;align-items:center;padding:0 8px;font-size:11.5px;color:{FAINT};font-weight:500">Yarrel</div>' +
                   items + SEP + act_row('grid', 'All projects', '<span class="k">G</span><span class="k">F</span>') + act_row('plus', 'New project'))
    return board('5A · Vercel: team in the sidebar, project in the top bar', sidebar('overview', hd), pane(proj), menu)


# --- B · Stacked: the logo and team on top, the project as a card under it --------------------------

def dir_b():
    hd = f'''<div style="height:44px;display:flex;align-items:center;padding:0 6px 0 10px">
      {LOGO}
      <button aria-label="Switch team" style="margin-left:auto;height:28px;display:flex;align-items:center;gap:6px;padding:0 6px 0 4px;border:0;border-radius:7px;background:rgba(255,255,255,.06);color:{SOFT};font-size:12.5px;cursor:pointer">{tile('YA', TEAM, 20, 6, 9)}Yarrel{ic(P['updown'], 12, '#6b7078', 2)}</button>
    </div>
    <button style="margin:2px 8px 6px;height:46px;display:flex;align-items:center;gap:10px;padding:0 10px 0 8px;border-radius:10px;border:1px solid rgba(255,255,255,.08);background:rgba(255,255,255,.025);text-align:left;cursor:pointer">
      {tile('SL', ORANGE, 26, 7, 11)}<span style="display:flex;flex-direction:column;gap:1px;min-width:0"><span style="color:{INK};font-weight:500;font-size:13.5px">Street Lights</span><span style="color:{FAINT};font-size:11.5px">production · sl.yarrel.io</span></span><span style="margin-left:auto;display:flex">{UPDOWN}</span>
    </button>'''
    teams = ''.join(menu_row(t, g, n, sub, cur) for t, g, n, sub, cur in TEAMS)
    menu = popover(118, 46, 290, f'<div style="height:26px;display:flex;align-items:center;padding:0 8px;font-size:11.5px;color:{FAINT};font-weight:500">Teams</div>' +
                   teams + SEP + act_row('settings', 'Team settings') + act_row('plus', 'New team'))
    return board('5B · Stacked: team beside the logo, project as a card', sidebar('overview', hd), pane(
        f'<span style="font-weight:500;color:{INK};font-size:14px;margin-right:10px">Overview</span>'), menu)


# --- C · One switcher, two columns: teams on the left, that team's projects on the right ------------

def dir_c():
    hd = f'''<div style="height:52px;display:flex;align-items:center;gap:9px;padding:0 6px 0 10px">
      {MARK}<span style="color:#3a3d43;font-size:16px;font-weight:300">/</span>
      <button style="height:40px;flex:1;min-width:0;display:flex;align-items:center;gap:9px;padding:0 6px;border:0;border-radius:8px;background:rgba(255,255,255,.06);text-align:left;cursor:pointer">
        {tile('SL', ORANGE, 24, 7, 10)}<span style="display:flex;flex-direction:column;gap:0;min-width:0"><span style="color:{FAINT};font-size:11px;line-height:14px">Yarrel</span><span style="color:{INK};font-weight:500;font-size:13.5px;line-height:18px">Street Lights</span></span><span style="margin-left:auto;display:flex">{UPDOWN}</span>
      </button>
    </div>'''
    teams = ''.join(
        f'<div style="height:34px;display:flex;align-items:center;gap:9px;padding:0 8px;border-radius:7px;background:{"rgba(255,255,255,.06)" if cur else "transparent"}">'
        f'{tile(t, g)}<span style="color:{INK if cur else TEXT}">{n}</span><span style="margin-left:auto;display:flex">{ic(P["right"], 12, FAINT, 2)}</span></div>'
        for t, g, n, _, cur in TEAMS)
    projs = ''.join(menu_row(t, g, n, e, cur=(n == 'Street Lights')) for t, g, n, e in YARREL)
    inner = (f'<div style="display:grid;grid-template-columns:200px 1fr;margin:-6px">'
             f'<div style="padding:6px;border-right:1px solid {LINE}"><div style="height:30px;display:flex;align-items:center;padding:0 8px;font-size:11.5px;color:{FAINT};font-weight:500">Teams</div>{teams}{SEP}{act_row("plus", "New team")}</div>'
             f'<div style="padding:6px"><div style="height:30px;display:flex;align-items:center;gap:8px;padding:0 8px;color:{FAINT};border-bottom:1px solid {LINE};margin:0 -6px 6px;padding-left:14px">{ic(P["search"], 13, FAINT, 1.7)}Find in Yarrel…</div>'
             f'{projs}{SEP}{act_row("grid", "All of Yarrel’s projects")}{act_row("plus", "New project")}</div></div>')
    menu = popover(14, 58, 560, inner)
    return board('5C · One switcher: team over project, two columns', sidebar('overview', hd), pane(
        f'<span style="font-weight:500;color:{INK};font-size:14px;margin-right:10px">Overview</span>'), menu)


# --- The all projects page (team scope) ---------------------------------------------------------------

def team_sidebar():
    hd = f'''<div style="height:44px;display:flex;align-items:center;gap:8px;padding:0 6px 0 10px">
      {MARK}<span style="color:#3a3d43;font-size:16px;font-weight:300">/</span>
      <button style="height:30px;flex:1;min-width:0;display:flex;align-items:center;gap:8px;padding:0 6px;border:0;border-radius:7px;background:transparent;color:#eceef0;font-size:13.5px;font-weight:500;cursor:pointer">{tile('YA', TEAM, 20, 6, 9)}Yarrel{plan('Self-hosted')}<span style="margin-left:auto;display:flex">{UPDOWN}</span></button>
    </div>'''
    from gen_r4 import SEARCH
    rows = (nav_row('Projects', 'grid', True) + nav_row('Activity', 'watch') + nav_row('Usage', 'data') +
            nav_row('Members', 'auth') + nav_row('Settings', 'settings'))
    admin = (f'<span style="height:24px;display:flex;align-items:center;padding:0 12px;margin-top:14px;font-size:12px;color:{FAINT};font-weight:500">Server</span>'
             + nav_row('Admin', 'shield'))
    return f'''<aside style="width:236px;flex-shrink:0;display:flex;flex-direction:column;gap:1px;padding:0 0 2px">
    {hd}
    {SEARCH}
    {rows}
    {admin}
    <div style="margin-top:auto;display:flex;flex-direction:column;gap:1px">
      <a href="#" style="height:30px;display:flex;align-items:center;gap:10px;padding:0 8px;margin:0 4px;border-radius:7px;color:#d0d3d8">{ic(P['spark'], 15, fill='#9aa4ff')}Ask Floor<span style="margin-left:auto;display:flex;gap:3px"><span class="k">⌘</span><span class="k">J</span></span></a>
      <a href="#" style="height:30px;display:flex;align-items:center;gap:10px;padding:0 8px;margin:0 4px;border-radius:7px;color:{MUTED}">{ic(P['docs'], 15, MUTED)}Docs</a>
      <div style="height:36px;display:flex;align-items:center;gap:9px;padding:0 8px;margin:6px 4px 0"><span style="width:22px;height:22px;border-radius:99px;background:#2b2d31;color:{TEXT};font-size:9.5px;font-weight:600;display:flex;align-items:center;justify-content:center">SK</span><span style="color:{SOFT}">Sara Khan</span></div>
    </div>
  </aside>'''


def strip(on, wait, off, n=18):
    tot = on + wait + off
    w = max(1, round(wait / tot * n)) if wait else 0
    o = max(1, round(off / tot * n)) if off else 0
    cells = ['rgba(76,195,138,.62)'] * (n - w - o) + ['rgba(226,163,54,.7)'] * w + ['rgba(255,255,255,.14)'] * o
    return '<div style="display:flex;gap:2px">' + ''.join(f'<span style="flex:1;height:8px;border-radius:2px;background:{c}"></span>' for c in cells) + '</div>'


def all_projects():
    projects = [
        ('SL', ORANGE, 'Street Lights', 'sl.yarrel.io', 'production', 7, 5, 2, 0, 'a41c9e2', 'Dim schedule moves to 11:00 pm', '12 min', '2 waiting to join', AMBER),
        ('WM', BLUE, 'Water Meters', 'meters.yarrel.io', 'production', 1240, 1198, 0, 42, '7f10b2c', 'Batch uploads every 15 min', '3 h', '', ''),
        ('AQ', PLUM, 'Air Quality', 'air.yarrel.io', 'staging', 64, 61, 0, 3, 'c02a9e1', 'PM2.5 alert rule for Gulberg', 'yesterday', 'Alert: PM2.5 over 150', '#e5484d'),
        ('PK', SAND, 'Parking Sensors', 'park.yarrel.io', 'production', 310, 302, 0, 8, '9b33d07', 'Occupancy view for Liberty', 'Dec 7', '', ''),
    ]
    cards = ''
    for t, g, n, host, env, tot, on, wait, off, sha, msg, when, need, needc in projects:
        envc = GREEN if env == 'production' else AMBER
        needs = (f'<div style="display:flex;align-items:center;gap:8px;height:28px;padding:0 10px;border-radius:8px;background:rgba(255,255,255,.03);border:1px solid {LINE};color:{SOFT};font-size:12px">'
                 f'<span style="width:6px;height:6px;border-radius:99px;background:{needc}"></span>{need}<span style="margin-left:auto;color:{FAINT}">Open</span></div>') if need else \
                f'<div style="height:28px;display:flex;align-items:center;color:{FAINT};font-size:12px">Nothing needs you</div>'
        cards += f'''<div style="border:1px solid {LINE};border-radius:12px;background:rgba(255,255,255,.015);padding:16px;display:flex;flex-direction:column;gap:14px">
          <div style="display:flex;align-items:center;gap:11px">{tile(t, g, 32, 9, 12)}<div style="display:flex;flex-direction:column;gap:1px;min-width:0"><span style="color:{INK};font-weight:500;font-size:14px">{n}</span><span style="color:{FAINT};font-size:12px">{host}</span></div>
            <span style="margin-left:auto;height:22px;display:flex;align-items:center;gap:6px;padding:0 8px;border-radius:99px;border:1px solid {LINE};font-size:11.5px;color:{SOFT}"><span style="width:6px;height:6px;border-radius:99px;background:{envc}"></span>{env}</span></div>
          <div style="display:flex;flex-direction:column;gap:7px"><div style="display:flex;align-items:baseline;gap:6px"><span class="n" style="color:{INK};font-size:18px;font-weight:600;letter-spacing:-.02em">{on:,}</span><span class="n" style="color:{FAINT}">of {tot:,} devices online</span></div>{strip(on, wait, off)}</div>
          <div style="display:flex;align-items:center;gap:8px;color:{MUTED};font-size:12.5px;min-width:0">{ic(P['deploys'], 13, FAINT)}<span class="mono" style="color:#9ba0a8">{sha}</span><span style="flex:1;min-width:0;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;color:{SOFT}">{msg}</span><span style="color:{FAINT}">{when}</span></div>
          {needs}
        </div>'''
    others = ''.join(
        f'<div style="height:40px;display:flex;align-items:center;gap:10px;border-bottom:1px solid rgba(255,255,255,.035)">{tile(t, g, 20, 6, 8.5)}<span style="color:{TEXT};white-space:nowrap">{n}</span><span style="color:{FAINT};font-size:12px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;min-width:0">{sub}</span><span style="margin-left:auto;color:{FAINT};font-size:12px">{ic(P["right"], 12, FAINT, 2)}</span></div>'
        for t, g, n, sub in [('BD', TEAL, 'Bus Depot', 'Lahore Transit · 18 cameras'), ('CC', TEAL, 'Cold Chain', 'Lahore Transit · staging'), ('HM', BLUE, 'Home Lab', 'Ali Hussnain · personal')])
    usage = ''.join(
        f'<div style="display:flex;flex-direction:column;gap:6px"><div style="display:flex;align-items:baseline;font-size:12.5px"><span style="color:{SOFT}">{l}</span><span class="n" style="margin-left:auto;color:{FAINT}">{v}</span></div>'
        f'<div style="height:5px;border-radius:99px;background:rgba(255,255,255,.06)"><div style="width:{pct}%;height:100%;border-radius:99px;background:{c}"></div></div></div>'
        for l, v, pct, c in [('Devices', '1,621', 54, GREEN), ('Messages today', '2.1 M', 38, GREEN), ('Storage', '182 GB of 500 GB', 36, VIOLET), ('Seats', '6 of 10', 60, MUTED)])
    feed = ''.join(
        f'<div style="height:38px;display:flex;align-items:center;gap:10px;border-bottom:1px solid rgba(255,255,255,.035);color:#7b8088">{tile(t, g, 18, 5, 8)}'
        f'<span style="color:{TEXT};white-space:nowrap">{who}</span><span style="flex:1;min-width:0;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{what}</span><span class="n" style="font-size:12px">{when}</span></div>'
        for t, g, who, what, when in [('SL', ORANGE, 'Street Lights', 'SL-GW-0201 and SL-GW-0202 asked to join', '6:12 pm'),
                                      ('AQ', PLUM, 'Air Quality', 'PM2.5 over 150 at Gulberg sensor 4', '5:47 pm'),
                                      ('WM', BLUE, 'Water Meters', 'Sara Khan deployed 7f10b2c', '3:02 pm'),
                                      ('PK', SAND, 'Parking Sensors', 'Ahmed Raza added 12 sensors at Liberty', '11:20 am')])
    pills = pill(f'All <span class="n" style="color:{FAINT};font-weight:400">4</span>', True) + pill('Production 3') + pill('Staging 1') + pill('Needs you 2')
    main = f'''<section aria-label="Projects" style="flex:1;min-width:0;border-radius:12px;background:#101112;border:1px solid {LINE};display:flex;flex-direction:column;overflow:hidden;position:relative">
    <div style="height:52px;flex-shrink:0;display:flex;align-items:center;gap:8px;padding:0 12px 0 20px;border-bottom:1px solid rgba(255,255,255,.05)">
      <span style="font-weight:500;color:{INK};font-size:14px">Projects</span><span class="n" style="color:{FAINT}">4</span>
      <span style="margin-left:auto;height:30px;width:260px;display:flex;align-items:center;gap:8px;padding:0 10px;border-radius:8px;border:1px solid {LINE};background:rgba(255,255,255,.02);color:{FAINT}">{ic(P['search'], 13, FAINT, 1.7)}Search projects…<span class="k" style="margin-left:auto">/</span></span>
      <span style="display:flex;border:1px solid {LINE};border-radius:8px;overflow:hidden"><span style="width:30px;height:28px;display:flex;align-items:center;justify-content:center;background:rgba(255,255,255,.07)">{ic(P['grid'], 13, SOFT)}</span><span style="width:30px;height:28px;display:flex;align-items:center;justify-content:center">{ic(P['filter'], 13, FAINT)}</span></span>
      <span style="height:30px;display:flex;align-items:center;gap:6px;padding:0 12px;border-radius:99px;background:{GREEN};color:#04140b;font-weight:500;box-shadow:inset 0 1px 0 rgba(255,255,255,.25)">{ic(P['plus'], 13, '#04140b', 2)}New project</span>
    </div>
    <div style="padding:22px 24px 0;display:grid;grid-template-columns:minmax(0,1fr) 300px;gap:20px">
      <div style="display:flex;flex-direction:column;gap:14px;min-width:0">
        <div style="display:flex;align-items:center;gap:6px">{pills}<span style="margin-left:auto;color:{FAINT};font-size:12px">Sorted by activity</span></div>
        <div style="display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:12px">{cards}</div>
        <div style="border:1px solid {LINE};border-radius:12px;background:rgba(255,255,255,.015);padding:12px 16px 4px">
          <div style="display:flex;align-items:center;margin-bottom:2px"><span style="font-weight:500;color:{INK}">Across Yarrel</span><span style="margin-left:auto;color:{FAINT};font-size:12px">Your time</span></div>{feed}
        </div>
      </div>
      <div style="display:flex;flex-direction:column;gap:12px">
        <div style="border:1px solid {LINE};border-radius:12px;background:rgba(255,255,255,.015);padding:14px 16px;display:flex;flex-direction:column;gap:12px">
          <div style="display:flex;align-items:center"><span style="font-weight:500;color:{INK}">Yarrel this month</span><span style="margin-left:auto;color:{FAINT};font-size:12px">Usage</span></div>{usage}
        </div>
        <div style="border:1px solid {LINE};border-radius:12px;background:rgba(255,255,255,.015);padding:12px 16px 4px">
          <div style="display:flex;align-items:center;margin-bottom:2px"><span style="font-weight:500;color:{INK}">In your other teams</span></div>{others}
        </div>
      </div>
    </div>
  </section>'''
    return board('5D · All projects, by team', team_sidebar(), main)


if __name__ == '__main__':
    boards = {'R5-Vercel': dir_a(), 'R5-Stacked': dir_b(), 'R5-TwoColumn': dir_c(), 'R5-Projects': all_projects()}
    for name, html in boards.items():
        open(os.path.join(OUT, name + '.dc.html'), 'w').write(forest(html))
        open(os.path.join(OUT, name + '-Light.dc.html'), 'w').write(light(html).replace('<title>5', '<title>Light · 5'))
    print('ok')
