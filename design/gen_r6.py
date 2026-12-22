"""Round 6: new project, safe hosting, loading and empty states."""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from gen_r4 import (  # noqa: E402
    AMBER, FAINT, GREEN, INK, LINE, MUTED, OUT, P, ROOT_STYLE, SEARCH, SOFT, TEXT, VIOLET,
    forest, head, ic, light, nav_row, pill, tail,
)
from gen_r5 import (  # noqa: E402
    BLUE, MARK, ORANGE, PLUM, SAND, SEP, TEAL, TEAM, UPDOWN, board, plan, tile,
)

RED = '#e5484d'
X = {
    'camera': 'M4 7h11v10H4zM15 10l5-3v10l-5-3',
    'release': 'M12 3l8 4.5v9L12 21l-8-4.5v-9zM12 12l8-4.5M12 12v9M12 12 4 7.5',
    'ai': 'M12 3l1.9 5.6L19.5 10l-5.6 1.9L12 17.5l-1.9-5.6L4.5 10l5.6-1.4z',
    'lock': 'M8 11V8a4 4 0 0 1 8 0v3M6 11h12v9H6z',
    'globe': 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM3 12h18M12 3c2.5 2.7 3.8 5.7 3.8 9s-1.3 6.3-3.8 9c-2.5-2.7-3.8-5.7-3.8-9S9.5 5.7 12 3',
    'ban': 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM5.6 5.6l12.8 12.8',
    'box': 'M4 7l8-4 8 4v10l-8 4-8-4zM4 7l8 4 8-4M12 11v10',
    'gauge': 'M4 16a8 8 0 1 1 16 0M12 16l4-5',
    'link': 'M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1',
    'radio': 'M12 12h.01M8.5 8.5a5 5 0 0 0 0 7M15.5 8.5a5 5 0 0 1 0 7M5.6 5.6a9 9 0 0 0 0 12.8M18.4 5.6a9 9 0 0 1 0 12.8',
    'mail': 'M4 6h16v12H4zM4 7l8 6 8-6',
    'cloud': 'M7 18a5 5 0 1 1 1-9.9A6 6 0 0 1 19 10a4 4 0 0 1-1 8z',
    'map': 'M9 4 3 6v14l6-2 6 2 6-2V4l-6 2zM9 4v14M15 6v14',
    'code': 'm8 8-4 4 4 4M16 8l4 4-4 4',
    'users': 'M9 11a4 4 0 1 0 0-8 4 4 0 0 0 0 8zM2 21a7 7 0 0 1 14 0M17 3.5a4 4 0 0 1 0 7.5M22 21a7 7 0 0 0-4-6.3',
    'server': 'M4 4h16v7H4zM4 13h16v7H4zM8 7.5h.01M8 16.5h.01',
}
P.update(X)


def toggle(on):
    bg = GREEN if on else 'rgba(255,255,255,.12)'
    left = 16 if on else 2
    return (f'<span role="switch" aria-checked="{"true" if on else "false"}" style="width:32px;height:18px;border-radius:99px;background:{bg};position:relative;flex-shrink:0;display:inline-block">'
            f'<span style="position:absolute;top:2px;left:{left}px;width:14px;height:14px;border-radius:99px;background:#ffffff;box-shadow:0 1px 2px rgba(0,0,0,.35)"></span></span>')


def chip(text, color=None):
    dot = f'<span style="width:6px;height:6px;border-radius:99px;background:{color}"></span>' if color else ''
    return (f'<span style="height:22px;display:inline-flex;align-items:center;gap:6px;padding:0 8px;border-radius:99px;border:1px solid rgba(255,255,255,.08);'
            f'font-size:11.5px;color:{SOFT};white-space:nowrap">{dot}{text}</span>')


def btn(label, primary=False, icon=None, danger=False):
    if primary:
        st = f'background:{GREEN};color:#04140b;font-weight:500;box-shadow:inset 0 1px 0 rgba(255,255,255,.25);border:0'
        icc = '#04140b'
    elif danger:
        st = f'border:1px solid rgba(229,72,77,.35);color:{RED};background:transparent'
        icc = RED
    else:
        st = f'border:1px solid rgba(255,255,255,.1);color:{TEXT};background:rgba(255,255,255,.03)'
        icc = SOFT
    i = ic(P[icon], 13, icc, 2) if icon else ''
    return f'<span style="height:30px;display:inline-flex;align-items:center;gap:6px;padding:0 13px;border-radius:99px;white-space:nowrap;{st}">{i}{label}</span>'


def card(inner, pad='16px', extra=''):
    return f'<div style="border:1px solid {LINE};border-radius:12px;background:rgba(255,255,255,.015);padding:{pad};{extra}">{inner}</div>'


def icon_tile(icon, color, size=30):
    return (f'<span style="width:{size}px;height:{size}px;border-radius:9px;background:rgba(255,255,255,.05);border:1px solid rgba(255,255,255,.07);'
            f'display:flex;align-items:center;justify-content:center;flex-shrink:0">{ic(P[icon], int(size * .53), color, 1.7)}</span>')


def meter(label, used, limit, pct, color=GREEN, note=''):
    return (f'<div style="display:flex;flex-direction:column;gap:7px"><div style="display:flex;align-items:baseline;gap:6px">'
            f'<span style="color:{SOFT}">{label}</span><span class="n" style="margin-left:auto;color:{INK};font-weight:500">{used}</span><span class="n" style="color:{FAINT}">of {limit}</span></div>'
            f'<div style="height:6px;border-radius:99px;background:rgba(255,255,255,.06)"><div style="width:{pct}%;height:100%;border-radius:99px;background:{color}"></div></div>'
            + (f'<span style="color:{FAINT};font-size:12px">{note}</span>' if note else '') + '</div>')


def team_head(t='YA', g=TEAM, name='Yarrel', badge='Self-hosted'):
    return f'''<div style="height:44px;display:flex;align-items:center;gap:8px;padding:0 6px 0 10px">
      {MARK}<span style="color:#3a3d43;font-size:16px;font-weight:300">/</span>
      <button style="height:30px;flex:1;min-width:0;display:flex;align-items:center;gap:8px;padding:0 6px;border:0;border-radius:7px;background:transparent;color:#eceef0;font-size:13.5px;font-weight:500;cursor:pointer;white-space:nowrap">{tile(t, g, 20, 6, 9)}{name}{plan(badge) if badge else ''}<span style="margin-left:auto;display:flex">{UPDOWN}</span></button>
    </div>'''


def label(text, top=14):
    return f'<span style="height:24px;display:flex;align-items:center;padding:0 12px;margin-top:{top}px;font-size:12px;color:{FAINT};font-weight:500">{text}</span>'


def foot(env_card):
    return f'''<div style="margin-top:auto;display:flex;flex-direction:column;gap:1px">
      <a href="#" style="height:30px;display:flex;align-items:center;gap:10px;padding:0 8px;margin:0 4px;border-radius:7px;color:#d0d3d8">{ic(P['spark'], 15, fill='#9aa4ff')}Ask Floor<span style="margin-left:auto;display:flex;gap:3px"><span class="k">⌘</span><span class="k">J</span></span></a>
      <a href="#" style="height:30px;display:flex;align-items:center;gap:10px;padding:0 8px;margin:0 4px;border-radius:7px;color:{MUTED}">{ic(P['docs'], 15, MUTED)}Docs</a>
      {env_card}
      <div style="height:36px;display:flex;align-items:center;gap:9px;padding:0 8px;margin:0 4px"><span style="width:22px;height:22px;border-radius:99px;background:#2b2d31;color:{TEXT};font-size:9.5px;font-weight:600;display:flex;align-items:center;justify-content:center">SK</span><span style="color:{SOFT}">Sara Khan</span></div>
    </div>'''


def env_card(kind):
    if kind == 'fleet':
        cells = ''.join(f'<span style="flex:1;height:12px;border-radius:2.5px;background:{c}"></span>' for c in ['rgba(76,195,138,.62)'] * 5 + ['rgba(226,163,54,.7)'] * 2)
        body = f'<div style="margin-top:9px;display:flex;gap:3px">{cells}</div><div class="n" style="margin-top:7px;font-size:11.5px;color:#6b7078">5 of 7 devices online · 2 waiting</div>'
    elif kind == 'cams':
        cells = ''.join(f'<span style="flex:1;height:12px;border-radius:2.5px;background:{c}"></span>' for c in ['rgba(76,195,138,.62)'] * 6 + ['rgba(255,255,255,.14)'])
        body = f'<div style="margin-top:9px;display:flex;gap:3px">{cells}</div><div class="n" style="margin-top:7px;font-size:11.5px;color:#6b7078">17 of 18 cameras streaming</div>'
    else:
        body = (f'<div class="n" style="margin-top:8px;display:flex;flex-direction:column;gap:4px;font-size:11.5px;color:#6b7078">'
                f'<span style="display:flex;gap:6px;align-items:center">{ic(P["deploys"], 12, FAINT)}2 apps and 1 site live</span>'
                f'<span style="display:flex;gap:6px;align-items:center">{ic(P["gauge"], 12, FAINT)}640 MB of 1 GB in use</span></div>')
    return f'''<div style="margin:8px 4px 4px;border:1px solid {LINE};border-radius:10px;background:rgba(255,255,255,.02);padding:10px 10px 9px">
        <div style="display:flex;align-items:center;gap:8px"><span style="width:7px;height:7px;border-radius:99px;background:{GREEN};box-shadow:0 0 0 3px rgba(76,195,138,.15)"></span><span style="color:{TEXT}">production</span><span style="margin-left:auto;display:flex">{ic(P['updown'], 12, FAINT, 2)}</span></div>
        {body}
      </div>'''


CORE = [('Overview', 'home'), ('Deploys', 'deploys'), ('Data', 'data'), ('Auth', 'auth'), ('Messages', 'messages'), ('Watch', 'watch')]


def project_sidebar(modules=None, active='Overview', env='web', team=('YA', TEAM, 'Yarrel', 'Self-hosted'), settings_open=False):
    rows = ''.join(nav_row(l, i, active == l) for l, i in CORE)
    rows += label('Fleet')
    for m, icon, badge in [('Devices', 'fleet', '2'), ('Releases', 'release', None), ('Cameras', 'camera', None)]:
        rows += nav_row(m, icon, active == m, badge)
    rows += label('Project', 10)
    rows += nav_row('Settings', 'settings', active == 'Settings')
    if settings_open:
        kids = [('General', False), ('Environments', False), ('Variables and secrets', False), ('Sign-in and access', False)]
        rows += ('<div style="position:relative;display:flex;flex-direction:column;gap:1px;margin:1px 0 3px">'
                 '<span style="position:absolute;left:20px;top:4px;bottom:4px;width:1px;background:rgba(255,255,255,.07)"></span>'
                 + ''.join(nav_row(l, None, a, child=True) for l, a in kids) + '</div>')
    return f'''<aside style="width:236px;flex-shrink:0;display:flex;flex-direction:column;gap:1px;padding:0 0 2px">
    {team_head(*team)}
    {SEARCH}
    {rows}
    {foot(env_card(env))}
  </aside>'''


def pane(crumbs, body, right='', project=('SL', ORANGE, 'Street Lights'), lbl='Page'):
    t, g, n = project
    trail = ''.join(
        (f'<span style="display:flex;margin:0 2px">{ic(P["right"], 12, FAINT, 2)}</span>' if i else '') +
        f'<span style="color:{INK if i == len(crumbs) - 1 else MUTED};{"font-weight:500" if i == len(crumbs) - 1 else ""};white-space:nowrap">{c}</span>'
        for i, c in enumerate(crumbs))
    return f'''<section aria-label="{lbl}" style="flex:1;min-width:0;border-radius:12px;background:#101112;border:1px solid {LINE};display:flex;flex-direction:column;overflow:hidden;position:relative">
    <div style="height:52px;flex-shrink:0;display:flex;align-items:center;gap:8px;padding:0 12px 0 16px;border-bottom:1px solid rgba(255,255,255,.05)">
      <button style="height:30px;display:flex;align-items:center;gap:8px;padding:0 8px 0 6px;border:1px solid rgba(255,255,255,.1);border-radius:8px;background:rgba(255,255,255,.06);color:{INK};font-size:13.5px;font-weight:500;cursor:pointer;white-space:nowrap">{tile(t, g)}{n}{UPDOWN}</button>
      <span style="color:#3a3d43;font-size:16px;margin:0 4px">/</span>{trail}
      <span style="margin-left:auto;display:flex;align-items:center;gap:8px">{right}<span style="height:28px;display:flex;align-items:center;gap:6px;padding:0 10px;border-radius:99px;border:1px solid rgba(255,255,255,.1);color:{TEXT};font-size:12.5px">{ic(P['spark'], 13, fill='#9aa4ff')}Ask Floor</span></span>
    </div>
    {body}
  </section>'''



# --- Shared pieces for the polished round 6 pages -----------------------------------------------------

SHADOW = 'box-shadow:0 1px 2px rgba(0,0,0,.25)'
SK_STYLE = ('<style>.sk{background:linear-gradient(90deg,rgba(255,255,255,.045) 0%,rgba(255,255,255,.095) 45%,rgba(255,255,255,.045) 90%);'
            'background-size:220% 100%;background-position:30% 0;animation:sk 1.5s ease-in-out infinite}'
            '@keyframes sk{from{background-position:120% 0}to{background-position:-120% 0}}</style>')
TONES = {'green': ('rgba(76,195,138,.12)', '#6fe0ac'), 'amber': ('rgba(226,163,54,.13)', '#e9b45a'),
         'red': ('rgba(229,72,77,.13)', RED), 'grey': ('rgba(255,255,255,.06)', SOFT), 'violet': ('rgba(125,135,232,.15)', '#a7afff')}


def badge(text, tone='grey', dot=True):
    bg, fg = TONES[tone]
    d = f'<span style="width:6px;height:6px;border-radius:99px;background:{fg}"></span>' if dot else ''
    return (f'<span style="height:22px;display:inline-flex;align-items:center;gap:6px;padding:0 8px;border-radius:99px;background:{bg};'
            f'color:{fg};font-size:12px;font-weight:500;white-space:nowrap">{d}{text}</span>')


def panel(title, body, desc='', right='', foot='', pad='14px 20px 18px', extra=''):
    hd = ''
    if title:
        d = f'<span style="color:{MUTED};font-size:12.5px;line-height:1.45">{desc}</span>' if desc else ''
        hd = (f'<div style="display:flex;align-items:flex-start;gap:12px;padding:16px 20px 0"><div style="display:flex;flex-direction:column;gap:3px;min-width:0">'
              f'<span style="color:{INK};font-weight:600;font-size:13.5px;letter-spacing:-.01em">{title}</span>{d}</div>'
              f'<span style="margin-left:auto;display:flex;gap:8px;align-items:center;flex-shrink:0">{right}</span></div>')
    ft = (f'<div style="display:flex;align-items:center;gap:10px;height:52px;flex-shrink:0;padding:0 14px 0 20px;border-top:1px solid {LINE};'
          f'background:rgba(255,255,255,.015);margin-top:auto">{foot}</div>') if foot else ''
    return (f'<div style="border:1px solid {LINE};border-radius:12px;background:rgba(255,255,255,.018);{SHADOW};display:flex;flex-direction:column;overflow:hidden;{extra}">'
            f'{hd}<div style="padding:{pad}">{body}</div>{ft}</div>')


def page_title(title, desc, right=''):
    return (f'<div style="display:flex;align-items:flex-end;gap:16px"><div style="display:flex;flex-direction:column;gap:6px;min-width:0">'
            f'<span style="color:{INK};font-size:24px;font-weight:600;letter-spacing:-.025em;line-height:1.15">{title}</span>'
            f'<span style="color:{MUTED};font-size:13.5px">{desc}</span></div><span style="margin-left:auto;display:flex;gap:8px;align-items:center">{right}</span></div>')


def utabs(items, cur):
    out = ''
    for it in items:
        name, n = it if isinstance(it, tuple) else (it, None)
        on = name == cur
        cnt = f'<span class="n" style="color:{FAINT};font-size:12px;font-weight:400">{n}</span>' if n else ''
        st = f'color:{INK};font-weight:500;box-shadow:inset 0 -2px 0 {INK}' if on else f'color:{MUTED}'
        out += f'<span style="display:flex;align-items:center;gap:6px;height:38px;margin-bottom:-1px;{st}">{name}{cnt}</span>'
    return f'<div style="display:flex;gap:24px;border-bottom:1px solid {LINE}">{out}</div>'


def seg(opts, cur):
    return ('<div style="display:inline-flex;padding:2px;border-radius:9px;border:1px solid rgba(255,255,255,.08);background:rgba(255,255,255,.02)">'
            + ''.join(f'<span style="height:26px;display:flex;align-items:center;gap:6px;padding:0 11px;border-radius:7px;white-space:nowrap;'
                      f'{"background:rgba(255,255,255,.09);color:" + INK + ";font-weight:500;" + SHADOW if o == cur else "color:" + MUTED}">{o}</span>' for o in opts) + '</div>')


def smooth(pts):
    d = f'M{pts[0][0]:.1f},{pts[0][1]:.1f}'
    for i in range(len(pts) - 1):
        p0 = pts[i - 1] if i else pts[i]
        p1, p2 = pts[i], pts[i + 1]
        p3 = pts[i + 2] if i + 2 < len(pts) else p2
        c1 = (p1[0] + (p2[0] - p0[0]) / 6, p1[1] + (p2[1] - p0[1]) / 6)
        c2 = (p2[0] - (p3[0] - p1[0]) / 6, p2[1] - (p3[1] - p1[1]) / 6)
        d += f' C{c1[0]:.1f},{c1[1]:.1f} {c2[0]:.1f},{c2[1]:.1f} {p2[0]:.1f},{p2[1]:.1f}'
    return d


def area(vals, w, h, gid, color=GREEN, limit=None, maxv=None, grid=3, dot=True):
    maxv = maxv or max(vals + [limit or 0]) * 1.12
    top = 4
    pts = [(i * w / (len(vals) - 1), top + (h - top) - v / maxv * (h - top)) for i, v in enumerate(vals)]
    d = smooth(pts)
    lines = ''.join(f'<line x1="0" x2="{w}" y1="{top + (h - top) * k / grid:.1f}" y2="{top + (h - top) * k / grid:.1f}" stroke="rgba(255,255,255,.05)" stroke-dasharray="2 4"/>' for k in range(grid))
    lim = ''
    if limit:
        y = top + (h - top) - limit / maxv * (h - top)
        lim = f'<line x1="0" x2="{w}" y1="{y:.1f}" y2="{y:.1f}" stroke="{AMBER}" stroke-opacity=".7" stroke-dasharray="4 4"/>'
    end = (f'<circle cx="{pts[-1][0]:.1f}" cy="{pts[-1][1]:.1f}" r="6" fill="{color}" fill-opacity=".18"/><circle cx="{pts[-1][0]:.1f}" cy="{pts[-1][1]:.1f}" r="3" fill="{color}"/>') if dot else ''
    return (f'<svg width="{w}" height="{h + 2}" viewBox="0 0 {w} {h + 2}" style="display:block;overflow:visible"><defs><linearGradient id="{gid}" x1="0" x2="0" y1="0" y2="1">'
            f'<stop offset="0" stop-color="{color}" stop-opacity=".26"/><stop offset="1" stop-color="{color}" stop-opacity="0"/></linearGradient></defs>'
            f'{lines}<path d="{d} L{w},{h} L0,{h} Z" fill="url(#{gid})"/><path d="{d}" fill="none" stroke="{color}" stroke-width="1.6" stroke-linejoin="round"/>{lim}{end}</svg>')


def stat(label, icon, value, unit, foot='', pct=None, color=GREEN, spark='', tag=''):
    top = (f'<div style="display:flex;align-items:center;gap:7px;color:{MUTED};font-size:12.5px;height:22px">{ic(P[icon], 13, FAINT)}{label}'
           f'<span style="margin-left:auto">{tag}</span></div>')
    num = (f'<div style="display:flex;align-items:baseline;gap:6px;margin-top:8px"><span class="n" style="color:{INK};font-size:26px;font-weight:600;letter-spacing:-.03em;line-height:1">{value}</span>'
           f'<span class="n" style="color:{FAINT};font-size:13px">{unit}</span></div>')
    bar = (f'<div style="margin-top:14px;height:4px;border-radius:99px;background:rgba(255,255,255,.06)"><div style="width:{pct}%;height:100%;border-radius:99px;background:{color}"></div></div>') if pct is not None else ''
    sp = f'<div style="margin-top:10px">{spark}</div>' if spark else ''
    ft = f'<div style="margin-top:10px;color:{FAINT};font-size:12px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{foot}</div>' if foot else ''
    return panel('', top + num + sp + bar + ft, pad='14px 18px 16px')


def kv(rows, last_border=False):
    return ''.join(f'<div style="height:36px;display:flex;align-items:center;gap:12px;{"border-bottom:1px solid rgba(255,255,255,.04)" if (i < len(rows) - 1 or last_border) else ""}">'
                   f'<span style="color:{MUTED}">{k}</span><span class="n" style="margin-left:auto;color:{TEXT};text-align:right;white-space:nowrap">{v}</span></div>' for i, (k, v) in enumerate(rows))


def avatar(t, size=22):
    return (f'<span style="width:{size}px;height:{size}px;border-radius:99px;background:#2b2d31;color:{TEXT};font-size:{size * .42:.1f}px;font-weight:600;'
            f'display:flex;align-items:center;justify-content:center;flex-shrink:0">{t}</span>')


def sk(w, h=10, r=5, extra=''):
    return f'<span class="sk" style="display:block;width:{w};height:{h}px;border-radius:{r}px;flex-shrink:0;{extra}"></span>'


def ghost(w, h=10, r=5, extra=''):
    return f'<span style="display:block;width:{w};height:{h}px;border-radius:{r}px;background:rgba(255,255,255,.05);flex-shrink:0;{extra}"></span>'


def team_side(active, team=('YA', TEAM, 'Yarrel', 'Self-hosted')):
    rows = ''.join(nav_row(l, i, l == active) for l, i in [('Projects', 'grid'), ('Activity', 'watch'), ('Usage', 'gauge'), ('Members', 'users'), ('Settings', 'settings')])
    return f'''<aside style="width:236px;flex-shrink:0;display:flex;flex-direction:column;gap:1px;padding:0 0 2px">
    {team_head(*team)}
    {SEARCH}
    {rows}
    {foot('')}
  </aside>'''


def plain_pane(crumbs, body, right='', lbl='Page'):
    trail = ''.join(
        (f'<span style="display:flex;margin:0 2px">{ic(P["right"], 12, FAINT, 2)}</span>' if i else '') +
        f'<span style="color:{INK if i == len(crumbs) - 1 else MUTED};{"font-weight:500" if i == len(crumbs) - 1 else ""};white-space:nowrap">{c}</span>'
        for i, c in enumerate(crumbs))
    return f'''<section aria-label="{lbl}" style="flex:1;min-width:0;border-radius:12px;background:#101112;border:1px solid {LINE};display:flex;flex-direction:column;overflow:hidden;position:relative">
    <div style="height:52px;flex-shrink:0;display:flex;align-items:center;gap:8px;padding:0 12px 0 20px;border-bottom:1px solid rgba(255,255,255,.05)">{trail}
      <span style="margin-left:auto;display:flex;align-items:center;gap:8px">{right}<span style="height:28px;display:flex;align-items:center;gap:6px;padding:0 10px;border-radius:99px;border:1px solid rgba(255,255,255,.1);color:{TEXT};font-size:12.5px">{ic(P['spark'], 13, fill='#9aa4ff')}Ask Floor</span></span>
    </div>
    {body}
  </section>'''


# --- 6A · Settings › Modules ------------------------------------------------------------------------

def modules_page():
    core = ['Deploys', 'Database and key-value', 'Files', 'Queues and schedules', 'Realtime', 'Auth', 'Email, SMS and push', 'Webhooks', 'Logs and alerts']
    core_html = panel('', f'''<div style="display:flex;align-items:center;gap:14px">{icon_tile("box", SOFT, 38)}
        <div style="display:flex;flex-direction:column;gap:3px;flex-shrink:0"><span style="display:flex;align-items:center;gap:8px;color:{INK};font-weight:600;font-size:14px">Core{badge("Always on", "green")}</span>
        <span style="color:{MUTED}">Every project gets these. They can't be turned off.</span></div>
        <div style="margin-left:auto;display:flex;flex-wrap:wrap;gap:6px;justify-content:flex-end;max-width:600px">{"".join(chip(c) for c in core)}</div></div>''', pad='16px 20px')

    def mod(icon, color, name, on, desc, adds, meta, when, needs=''):
        need = f'<span style="color:{FAINT};font-size:12px;display:flex;align-items:center;gap:5px">{ic(P["link"], 12, FAINT)}{needs}</span>' if needs else ''
        glow = 'border-color:rgba(76,195,138,.22);background:linear-gradient(180deg,rgba(76,195,138,.06),rgba(76,195,138,0) 55%),rgba(255,255,255,.018)' if on else ''
        return (f'<div style="border:1px solid {LINE};border-radius:12px;background:rgba(255,255,255,.018);{SHADOW};display:flex;flex-direction:column;overflow:hidden;{glow}">'
                f'<div style="padding:16px 18px 16px;display:flex;flex-direction:column;flex:1">'
                f'<div style="display:flex;align-items:center;gap:12px">{icon_tile(icon, color, 36)}<div style="display:flex;flex-direction:column;gap:2px"><span style="color:{INK};font-weight:600;font-size:14px">{name}</span>{need}</div>'
                f'<span style="margin-left:auto;display:flex;align-items:center;gap:10px">{badge("On", "green") if on else badge("Off", "grey", False)}{toggle(on)}</span></div>'
                f'<p style="margin:12px 0 0;color:{SOFT};line-height:1.55">{desc}</p>'
                f'<div style="margin-top:auto;padding-top:12px;display:flex;flex-wrap:wrap;gap:6px;align-items:center"><span style="color:{FAINT};font-size:12px;margin-right:2px">Adds</span>{"".join(chip(a) for a in adds)}</div></div>'
                f'<div style="height:40px;display:flex;align-items:center;gap:8px;padding:0 18px;border-top:1px solid {LINE};background:rgba(255,255,255,.015);color:{FAINT};font-size:12px">{meta}<span style="margin-left:auto">{when}</span></div></div>')

    mods = (
        mod('fleet', GREEN, 'Devices', True, 'Onboard hardware with claim codes, give each device a key and a token, and talk to it over MQTT: config, commands, health and telemetry into your database.',
            ['Devices', 'Map', 'Types', 'Telemetry', 'Provisioning'], f'{ic(P["fleet"], 12, FAINT)}7 devices · MQTT on :8883', 'On since Dec 4')
        + mod('release', VIOLET, 'Releases', True, 'Ship signed firmware and edge models in rings (5%, 25%, 100%), pause on failures, and see every device\'s install.',
              ['Releases', 'Rollouts'], f'{ic(P["release"], 12, FAINT)}3.1.0 rolling out to Ring 1', 'On since Dec 5', needs='Needs Devices')
        + mod('camera', '#e9b45a', 'Cameras', False, 'Stream RTSP and SRT cameras through Floor, hand out short viewer links, take snapshots and record.',
              ['Cameras', 'Recordings'], f'{ic(P["server"], 12, FAINT)}Runs on MediaMTX on this server', '')
        + mod('ai', '#9aa4ff', 'AI', False, 'Hosted models and OCR for your backend: read meter photos, number plates and documents without running a GPU.',
              ['AI', 'Usage'], f'{ic(P["gauge"], 12, FAINT)}Billed per call by your AI provider', '')
    )
    hist = [('SK', 'Sara Khan', 'turned on', 'Releases', 'Dec 5'), ('SK', 'Sara Khan', 'turned on', 'Devices', 'Dec 4'),
            ('AR', 'Ahmed Raza', 'turned off', 'Cameras', 'Nov 28')]
    hrows = ''.join(f'<div style="display:flex;gap:10px;align-items:center;height:40px;{"border-top:1px solid rgba(255,255,255,.04)" if i else ""}">{avatar(a)}'
                    f'<span style="color:{SOFT}"><span style="color:{TEXT}">{n}</span> {v} <span style="color:{INK};font-weight:500">{m}</span></span>'
                    f'<span style="margin-left:auto;color:{FAINT};font-size:12px">{w}</span></div>' for i, (a, n, v, m, w) in enumerate(hist))
    hist_card = panel('Recent changes', hrows, desc='Turning Devices off stops device tokens and claim codes. Devices stay in the registry until you remove them.', right=f'<span style="color:{MUTED};font-size:12px">Audit log</span>', pad='6px 20px 6px')
    body = f'''<div style="flex:1;overflow:hidden;padding:26px 32px;display:flex;flex-direction:column;gap:16px">
        {page_title('Modules', "Turn on what Street Lights needs. A module that's off is hidden, and its data stays.", btn('Read about modules', icon='docs'))}
        {core_html}
        <div style="display:grid;grid-template-columns:1fr 1fr;gap:14px">{mods}</div>
        {hist_card}
    </div>'''
    return board('6A · Settings › Modules', project_sidebar(['Devices', 'Releases'], 'Settings', 'fleet', settings_open=True),
                 pane(['Settings', 'Modules'], body, lbl='Modules'))


# --- 6B · New project, as a page ---------------------------------------------------------------------

def new_project(mode='repo'):
    def tmpl(icon, color, name, desc, mods, sel=False):
        bd = 'border:1.5px solid rgba(76,195,138,.6);background:linear-gradient(180deg,rgba(76,195,138,.08),rgba(76,195,138,.02))' if sel else f'border:1px solid {LINE};background:rgba(255,255,255,.018)'
        dot = (f'<span style="width:16px;height:16px;border-radius:99px;border:1.5px solid {GREEN};display:flex;align-items:center;justify-content:center;box-sizing:border-box;flex-shrink:0"><span style="width:8px;height:8px;border-radius:99px;background:{GREEN}"></span></span>'
               if sel else '<span style="width:16px;height:16px;border-radius:99px;border:1.5px solid rgba(255,255,255,.18);display:block;box-sizing:border-box;flex-shrink:0"></span>')
        return (f'<div role="radio" aria-checked="{"true" if sel else "false"}" style="border-radius:12px;padding:14px;{bd};{SHADOW};display:flex;flex-direction:column;gap:10px">'
                f'<div style="display:flex;align-items:center;gap:10px">{icon_tile(icon, color, 30)}<span style="margin-left:auto">{dot}</span></div>'
                f'<span style="color:{INK};font-weight:600;font-size:13.5px">{name}</span>'
                f'<span style="color:{MUTED};line-height:1.5;font-size:12.5px;flex:1">{desc}</span>'
                f'<div style="display:flex;gap:5px;flex-wrap:wrap">{mods}</div></div>')
    core = chip('Core')
    tmpls = (tmpl('fleet', GREEN, 'Connected product', 'A device fleet with a dashboard, telemetry and firmware rollouts.', chip('Device SDK') + chip('Next.js'), True)
             + tmpl('camera', '#e9b45a', 'Camera network', 'Cameras with live viewing, snapshots and recording.', chip('RTSP') + chip('Next.js'))
             + tmpl('code', VIOLET, 'API for devices', 'A backend your devices and apps call.', chip('Hono'))
             + tmpl('box', SOFT, 'Blank', 'An empty project. Bring your own code.', ''))

    def check(name, icon, color, on, note):
        box = (f'<span style="width:16px;height:16px;border-radius:5px;background:{GREEN};display:flex;align-items:center;justify-content:center">{ic(P["check"], 11, "#04140b", 2.6)}</span>'
               if on else '<span style="width:16px;height:16px;border-radius:5px;border:1.5px solid rgba(255,255,255,.2);box-sizing:border-box"></span>')
        return (f'<div role="checkbox" aria-checked="{"true" if on else "false"}" style="height:40px;display:flex;align-items:center;gap:10px;padding:0 12px;border-radius:10px;border:1px solid {LINE};background:rgba(255,255,255,.018)">'
                f'{box}{ic(P[icon], 14, color)}<span style="color:{TEXT}">{name}</span><span style="color:{FAINT};font-size:12px;margin-left:auto">{note}</span></div>')

    def field(lab, val, hint='', prefix='', w='1'):
        pre = f'<span style="color:{FAINT}">{prefix}</span>' if prefix else ''
        return (f'<div style="display:flex;flex-direction:column;gap:6px;flex:{w};min-width:0"><span style="color:{SOFT};font-size:12.5px;font-weight:500">{lab}</span>'
                f'<div style="height:36px;display:flex;align-items:center;gap:4px;padding:0 12px;border-radius:9px;border:1px solid rgba(255,255,255,.1);background:rgba(255,255,255,.025);color:{INK};white-space:nowrap">{pre}{val}</div>'
                + (f'<span style="color:{FAINT};font-size:12px">{hint}</span>' if hint else '') + '</div>')

    def step(n, title, desc, inner, done=False):
        num = (f'<span style="width:24px;height:24px;border-radius:99px;flex-shrink:0;display:flex;align-items:center;justify-content:center;font-size:12px;font-weight:600;'
               f'{"background:" + GREEN + ";color:#04140b" if done else "border:1px solid rgba(255,255,255,.14);color:" + SOFT}">{ic(P["check"], 12, "#04140b", 2.6) if done else n}</span>')
        return (f'<div style="display:flex;gap:14px"><div style="display:flex;flex-direction:column;align-items:center;gap:6px">{num}<span style="flex:1;width:1px;background:rgba(255,255,255,.07)"></span></div>'
                f'<div style="flex:1;min-width:0;display:flex;flex-direction:column;gap:10px;padding-bottom:16px"><div style="display:flex;align-items:baseline;gap:10px;height:24px">'
                f'<span style="color:{INK};font-weight:600;font-size:14px">{title}</span><span style="color:{FAINT};font-size:12.5px">{desc}</span></div>{inner}</div></div>')

    team_sel = (f'<div style="display:flex;flex-direction:column;gap:6px;width:200px;flex-shrink:0"><span style="color:{SOFT};font-size:12.5px;font-weight:500">Team</span>'
                f'<div style="height:36px;display:flex;align-items:center;gap:8px;padding:0 10px;border-radius:9px;border:1px solid rgba(255,255,255,.1);background:rgba(255,255,255,.025);color:{INK}">{tile("YA", TEAM, 18, 5, 8)}Yarrel<span style="margin-left:auto;display:flex">{UPDOWN}</span></div></div>')
    s1 = step(1, 'Name it', '', f'<div style="display:flex;gap:12px">{field("Name", "Visitor Passes")}{field("Slug", "visitor-passes", prefix="yarrel /")}{team_sel}</div>', done=True)
    start_seg = lambda cur: seg([f'{ic(P["code"], 13, MUTED)}Import a repository', f'{ic(P["box"], 13, MUTED)}Start from a template', f'{ic(P["plus"], 13, MUTED)}Blank'], cur)
    if mode == 'template':
        s2 = step(2, 'Start from', 'Starter code that deploys right away.',
                  f'<div>{start_seg(f"{ic(P[chr(98) + chr(111) + chr(120)], 13, MUTED)}Start from a template")}</div><div role="radiogroup" style="display:grid;grid-template-columns:repeat(4,1fr);gap:10px">{tmpls}</div>')
        repos = [('visitor-passes', 'TypeScript · Hono', '2 h ago', False), ('yarrel-web', 'TypeScript · Next.js', 'yesterday', False), ('meter-reader', 'Rust · Axum', 'Dec 2', False)]
        rrows = ''.join(f'<div style="height:44px;display:flex;align-items:center;gap:10px;padding:0 14px;{"border-top:1px solid rgba(255,255,255,.04);" if i else ""}">'
                        f'{ic(P["code"], 14, FAINT)}<span style="color:{INK};font-weight:500">yarrel/{n}</span><span style="color:{FAINT};font-size:12px">{lang}</span>'
                        f'<span style="margin-left:auto;color:{FAINT};font-size:12px">{when}</span>{btn("Use")}</div>' for i, (n, lang, when, sel) in enumerate(repos))
        s4 = ''
        s3 = step(3, 'Connect a repository', 'Optional. You can connect one later.',
                  f'<div style="border:1px solid {LINE};border-radius:12px;overflow:hidden;background:rgba(255,255,255,.018)">'
                  f'<div style="height:40px;display:flex;align-items:center;gap:8px;padding:0 14px;border-bottom:1px solid {LINE};color:{FAINT}">{ic(P["search"], 13, FAINT)}Search yarrel on GitHub…<span style="margin-left:auto;color:{MUTED};font-size:12px">Skip for now</span></div>{rrows}</div>')
    else:
        repo = (f'<div style="height:52px;display:flex;align-items:center;gap:12px;padding:0 10px 0 14px;border-radius:12px;border:1px solid rgba(76,195,138,.3);background:rgba(76,195,138,.04)">'
                f'{icon_tile("code", GREEN, 30)}<span style="display:flex;flex-direction:column;gap:1px"><span style="color:{INK};font-weight:500">yarrel/visitor-passes</span><span style="color:{FAINT};font-size:12px">main · 9b33d07 · pushed 2 h ago</span></span>'
                f'<span style="margin-left:auto;display:flex;align-items:center;gap:10px">{badge("floor.toml found", "green")}{btn("Change")}</span></div>')
        s2 = step(2, 'Start from', '', f'<div>{start_seg(f"{ic(P[chr(99) + chr(111) + chr(100) + chr(101)], 13, MUTED)}Import a repository")}</div>{repo}')

        def src(kind):
            return {'toml': badge('floor.toml', 'green', False), 'det': badge('Detected', 'violet', False), 'def': badge('Default', 'grey', False), 'edit': badge('Edited', 'amber', False)}[kind]

        def setting(lab, val, kind, mono=True, chev=False):
            edited = kind == 'edit'
            return (f'<div style="display:flex;flex-direction:column;gap:6px;min-width:0"><div style="display:flex;align-items:center;height:22px"><span style="color:{SOFT};font-size:12.5px;font-weight:500">{lab}</span><span style="margin-left:auto">{src(kind)}</span></div>'
                    f'<div {"class=" + chr(34) + "mono" + chr(34) if mono else ""} style="height:32px;display:flex;align-items:center;gap:6px;padding:0 10px;border-radius:8px;border:1px solid {"rgba(226,163,54,.45)" if edited else "rgba(255,255,255,.1)"};background:rgba(255,255,255,.025);color:{INK};font-size:{12 if mono else 13}px;white-space:nowrap;overflow:hidden">{val}'
                    + (f'<span style="margin-left:auto;display:flex">{UPDOWN}</span>' if chev else '') + '</div></div>')
        grid = (f'<div style="display:grid;grid-template-columns:1fr 1fr;gap:10px 14px">'
                + setting('Framework', f'{ic(P["code"], 13, "#9aa4ff")}Hono on Node 22', 'det', False, True)
                + setting('Root directory', './', 'def')
                + setting('Build', 'bun run build', 'toml')
                + setting('Start', 'bun run start', 'toml')
                + setting('Memory and CPU', '1,024 MB · 1 core', 'edit', False)
                + setting('Outbound', 'api.github.com, maps.googleapis.com', 'toml') + '</div>')
        s3 = step(3, 'Build and run', 'Read from floor.toml and the repo. Change anything.',
                  f'<div style="border:1px solid {LINE};border-radius:12px;background:rgba(255,255,255,.018);{SHADOW};overflow:hidden">'
                  f'<div style="height:40px;display:flex;align-items:center;gap:8px;padding:0 14px;border-bottom:1px solid {LINE};color:{MUTED};font-size:12.5px">{ic(P["docs"], 13, FAINT)}<span class="mono" style="color:{SOFT};font-size:12px">floor.toml</span>1 app, 2 outbound hosts'
                  f'<span style="margin-left:auto;color:{FAINT};font-size:12px">+ 3 variables from .env.example</span></div>'
                  f'<div style="padding:12px 14px 14px">{grid}</div>'
                  f'<div style="height:42px;display:flex;align-items:center;gap:10px;padding:0 14px;border-top:1px solid {LINE};background:rgba(255,255,255,.015)">{toggle(True)}<span style="color:{TEXT}">Open a pull request with my changes to floor.toml</span><span style="margin-left:auto;color:{FAINT};font-size:12px">1 change: memory 512 → 1,024 MB</span></div></div>')
        s4 = ''
    sidebar_mini = ''.join(f'<span style="display:flex;align-items:center;gap:7px;height:24px;color:{MUTED};font-size:12px">{ic(P[i], 13, FAINT)}{l}</span>' for l, i in CORE)
    summary = panel('', f'''<div style="display:flex;align-items:center;gap:12px">{tile("VP", "linear-gradient(140deg,#7d87e8,#5e6ad2)", 40, 11, 14)}
          <div style="display:flex;flex-direction:column;gap:3px;min-width:0"><span style="color:{INK};font-weight:600;font-size:15px;letter-spacing:-.01em">Visitor Passes</span><span class="mono" style="color:{FAINT};font-size:12px">yarrel / visitor-passes</span></div></div>
        <div style="margin-top:14px">{kv([("Team", "Yarrel"), ("Template", "Connected product"), ("Environment", "production"), ("Address", "visitor-passes.yarrel.io"), ("Repository", "Connect later")]) if mode == "template" else kv([("Team", "Yarrel"), ("Repository", "yarrel/visitor-passes"), ("Settings", "floor.toml, 1 edit"), ("Environment", "production"), ("Address", "visitor-passes.yarrel.io")])}</div>
        <div style="margin-top:16px;height:38px;display:flex;align-items:center;justify-content:center;gap:8px;border-radius:10px;background:{GREEN};color:#04140b;font-weight:500;box-shadow:inset 0 1px 0 rgba(255,255,255,.25)">Create project<span style="display:flex;gap:3px;opacity:.7"><span class="k" style="border-color:rgba(4,20,11,.25);color:#04140b">⌘</span><span class="k" style="border-color:rgba(4,20,11,.25);color:#04140b">↵</span></span></div>
        <p style="margin:10px 0 0;color:{FAINT};font-size:12px;line-height:1.5;text-align:center">{"Nothing runs until the first deploy." if mode == "template" else "Creates the project, then deploys main."}</p>''', pad='18px 18px 16px')
    body = f'''<div style="flex:1;overflow:hidden;padding:24px 32px;display:grid;grid-template-columns:minmax(0,1fr) 320px;gap:32px">
        <div style="display:flex;flex-direction:column;gap:20px;min-width:0">
          {page_title('New project', 'One backend for one product: its devices, database, sign-in and deploys.')}
          <div style="display:flex;flex-direction:column">{s1}{s2}{s3}{s4}</div>
        </div>
        <div style="padding-top:4px">{summary}</div>
    </div>'''
    return board('6B · New project, from a repository' if mode == 'repo' else '6B · New project, from a template', team_side('Projects'),
                 plain_pane(['Projects', 'New project'], body, right=f'<span style="color:{FAINT};font-size:12px;display:flex;align-items:center;gap:6px"><span class="k">Esc</span>to cancel</span>', lbl='New project'))


# --- 6C · The sidebar with and without modules ---------------------------------------------------------

def sidebars():
    def col(title, note, side):
        return f'''<div style="display:flex;flex-direction:column;gap:14px;width:420px">
      <div style="display:flex;flex-direction:column;gap:4px;height:62px"><span style="color:{TEXT};font-size:15px;font-weight:500">{title}</span><span style="color:{MUTED};font-size:13px;line-height:1.5">{note}</span></div>
      <div style="width:254px;height:720px;border-radius:14px;border:1px solid {LINE};background:#08090a;overflow:hidden;position:relative;display:flex;padding:8px;box-sizing:border-box">{side}</div>
    </div>'''
    web = project_sidebar([], 'Overview', 'web', ('YA', TEAM, 'Yarrel', 'Self-hosted'))
    iot = project_sidebar(['Devices', 'Releases'], 'Devices', 'fleet')
    cam = project_sidebar(['Cameras'], 'Cameras', 'cams', ('LT', TEAL, 'Lahore Transit', ''))
    return head('6C · The sidebar follows the modules') + f'''<div style="{ROOT_STYLE};flex-direction:column;gap:26px;padding:44px 40px;background:#0b0c0d">
  <div style="display:flex;align-items:center;gap:12px">{MARK.replace('width="18" height="18"', 'width="26" height="26"')}<span style="color:{TEXT};font-size:20px;font-weight:500;letter-spacing:-.015em">The sidebar shows the core, then the modules a project turned on</span></div>
  <div style="display:flex;gap:24px">
    {col('Visitor Passes · web app', 'Core only. No Fleet, Map or Cameras it would never use. The footer shows apps and memory instead of devices.', web)}
    {col('Street Lights · connected product', 'Devices and Releases under their own Modules label, with the waiting count. The footer keeps the fleet strip.', iot)}
    {col('Bus Depot · cameras', 'Cameras alone, without Devices. The footer counts streaming cameras.', cam)}
  </div>
</div>
''' + tail()


# --- 6D · A module that's off ---------------------------------------------------------------------------

def module_off():
    feats = [('fleet', 'Claim codes and onboarding', 'Print a code, the device claims itself, you approve it here.'),
             ('radio', 'MQTT, built in', 'Each device gets a key and an hourly token. No broker to run.'),
             ('data', 'Telemetry into your database', 'Ingest rules write readings straight into Postgres tables.'),
             ('sliders', 'Config and commands', 'Desired vs reported config, and commands tracked until acked.')]
    fhtml = ''.join(f'<div style="display:flex;gap:12px;padding:14px;border-radius:12px;border:1px solid {LINE};background:rgba(255,255,255,.015)">{icon_tile(i, GREEN, 30)}'
                    f'<div style="display:flex;flex-direction:column;gap:3px"><span style="color:{INK};font-weight:500">{t}</span><span style="color:{MUTED};line-height:1.5;font-size:12.5px">{d}</span></div></div>' for i, t, d in feats)
    others = ''.join(f'<div style="height:44px;display:flex;align-items:center;gap:10px;border-bottom:1px solid rgba(255,255,255,.035)">{icon_tile(i, c, 26)}<span style="color:{TEXT}">{n}</span><span style="color:{FAINT};font-size:12px">{s}</span><span style="margin-left:auto">{toggle(False)}</span></div>'
                     for i, c, n, s in [('release', VIOLET, 'Releases', 'needs Devices'), ('camera', '#e9b45a', 'Cameras', 'live video'), ('ai', '#9aa4ff', 'AI', 'models and OCR')])
    body = f'''<div style="flex:1;overflow:hidden;display:flex;justify-content:center;align-items:flex-start;padding-top:64px">
      <div style="width:640px;display:flex;flex-direction:column;gap:22px">
        <div style="display:flex;flex-direction:column;align-items:center;gap:14px;text-align:center">
          {icon_tile('fleet', GREEN, 52)}
          <span style="color:{INK};font-size:22px;font-weight:600;letter-spacing:-.02em">Devices is off for Visitor Passes</span>
          <span style="color:{MUTED};font-size:14px;line-height:1.55;max-width:520px">Turn it on to connect hardware to this project. It adds Devices, Map, Types, Telemetry and Provisioning to the sidebar, and you can turn it off again.</span>
          <div style="display:flex;gap:8px;margin-top:4px">{btn('Turn on Devices', True)}{btn('Read the docs', icon='docs')}</div>
          <span style="color:{FAINT};font-size:12px">Only project owners can turn modules on. Sara Khan and Ahmed Raza are owners.</span>
        </div>
        <div style="display:grid;grid-template-columns:1fr 1fr;gap:10px">{fhtml}</div>
        {card(f'<div style="display:flex;align-items:center;margin-bottom:2px"><span style="color:{INK};font-weight:500">Other modules</span><span style="margin-left:auto;color:{FAINT};font-size:12px">Settings › Modules</span></div>{others}', '12px 16px 4px')}
      </div>
    </div>'''
    return board('6D · A module that is off', project_sidebar([], None, 'web'),
                 pane(['Devices'], body, project=('VP', 'linear-gradient(140deg,#7d87e8,#5e6ad2)', 'Visitor Passes'), lbl='Devices'))



# --- 6E · Team usage and limits (customer) ---------------------------------------------------------------

APPS = [('bus-api', 'Bus Depot', 'production', 512, '1', 'Running', 'green', '9b33d07', '2 h ago', GREEN),
        ('alerts', 'Cold Chain', 'production', 128, '0.25', 'Running', 'green', 'c02a9e1', 'yesterday', VIOLET),
        ('cold-api', 'Cold Chain', 'staging', 128, '0.25', 'Idle', 'grey', 'c02a9e1', 'yesterday', '#35b9a5')]


def team_usage():
    stats = (stat('Apps running', 'deploys', '3', 'of 3', 'A new app needs one removed', 100, AMBER, tag=badge('At limit', 'amber'))
             + stat('Memory', 'gauge', '768', 'of 1,024 MB', 'Caps of all apps added up', 75)
             + stat('CPU', 'sliders', '1.5', 'of 2 cores', 'Caps of all apps added up', 75)
             + stat('Storage', 'data', '22.2', 'of 60 GB', 'Databases 4.2 GB · files 18 GB', 37, VIOLET))
    segs = ''.join(f'<span style="width:{m / 1024 * 100:.2f}%;height:100%;background:{c};{"border-radius:6px 0 0 6px;" if i == 0 else ""}box-shadow:inset -2px 0 0 #101112"></span>' for i, (_, _, _, m, *_r, c) in enumerate(APPS))
    stack = (f'<div style="height:12px;display:flex;border-radius:6px;overflow:hidden;background:repeating-linear-gradient(135deg,rgba(255,255,255,.05) 0 4px,rgba(255,255,255,.02) 4px 8px)">{segs}</div>'
             f'<div style="display:flex;gap:18px;margin-top:10px;font-size:12px">'
             + ''.join(f'<span style="display:flex;align-items:center;gap:6px;color:{MUTED}"><span style="width:8px;height:8px;border-radius:3px;background:{c}"></span>{a}<span class="n" style="color:{FAINT}">{m} MB</span></span>' for a, _, _, m, *_r, c in APPS)
             + f'<span style="display:flex;align-items:center;gap:6px;color:{MUTED};margin-left:auto"><span style="width:8px;height:8px;border-radius:3px;background:rgba(255,255,255,.12)"></span>Free<span class="n" style="color:{FAINT}">256 MB</span></span></div>')
    grid = 'display:grid;grid-template-columns:minmax(0,1.6fr) 1.3fr .6fr .9fr 1.1fr;align-items:center;column-gap:14px'
    hdr = ''.join(f'<span style="color:{FAINT};font-size:12px">{h}</span>' for h in ['App', 'Memory cap', 'CPU', 'State', 'Last deploy'])
    rows = ''.join(f'<div style="{grid};height:46px;border-top:1px solid rgba(255,255,255,.04)">'
                   f'<span style="display:flex;align-items:center;gap:10px;min-width:0"><span style="width:8px;height:8px;border-radius:3px;background:{c};flex-shrink:0"></span><span style="display:flex;flex-direction:column;min-width:0"><span style="color:{INK};font-weight:500">{a}</span><span style="color:{FAINT};font-size:12px;white-space:nowrap">{p} · {e}</span></span></span>'
                   f'<span style="display:flex;align-items:center;gap:10px"><span class="n" style="color:{TEXT};width:56px">{m} MB</span><span style="flex:1;height:4px;border-radius:99px;background:rgba(255,255,255,.06)"><span style="display:block;width:{m / 512 * 100:.0f}%;height:100%;border-radius:99px;background:{c}"></span></span></span>'
                   f'<span class="n" style="color:{TEXT}">{cpu}</span><span>{badge(s, tone)}</span>'
                   f'<span style="display:flex;flex-direction:column"><span class="mono" style="color:{SOFT};font-size:12px">{sha}</span><span style="color:{FAINT};font-size:12px">{when}</span></span></div>'
                   for a, p, e, m, cpu, s, tone, sha, when, c in APPS)
    apps = panel('Memory by app', f'{stack}<div style="{grid};height:34px;margin-top:16px">{hdr}</div>{rows}',
                 desc='Each app\'s memory cap against the team\'s 1,024 MB. Sites don\'t count.', right=btn('All deploys'), pad='16px 20px 6px')
    trend = [256, 256, 384, 384, 384, 512, 512, 448, 512, 640, 640, 576, 640, 640, 768, 768, 704, 768, 768, 896, 768, 768, 768, 768]
    chart = panel('Memory, last 30 days', area(trend, 288, 100, 'u1', GREEN, limit=1024, maxv=1100)
                  + f'<div style="display:flex;color:{FAINT};font-size:11.5px;margin-top:8px"><span>Nov 10</span><span style="margin-left:auto">today</span></div>',
                  right=f'<span style="display:flex;align-items:center;gap:6px;color:{FAINT};font-size:12px"><span style="width:12px;border-top:1.5px dashed {AMBER}"></span>Limit</span>', pad='14px 20px 16px')
    limits = panel('Your limits', kv([('Apps at once', '3'), ('Memory, all apps', '1,024 MB'), ('CPU, all apps', '2 cores'), ('One app, at most', '1,024 MB · 2 cores'), ('Runtime', 'gVisor')]),
                   desc='Set by Floor.', right=badge('Early access', 'violet', False), pad='6px 20px 8px')
    ev = [('ban', '#e9b45a', 'Deploy refused', 'worker in Cold Chain would be a 4th app', '14 min ago'),
          ('deploys', GREEN, 'bus-api deployed', 'Bus Depot · production · 512 MB, 1 core', '2 h ago'),
          ('gauge', VIOLET, 'Memory limit raised', '512 MB to 1,024 MB, by Floor', 'Dec 6')]
    events = panel('Events', ''.join(f'<div style="display:flex;align-items:center;gap:12px;height:40px;{"border-top:1px solid rgba(255,255,255,.04)" if i else ""}">{icon_tile(icn, c, 26)}'
                                     f'<span style="color:{INK};font-weight:500">{t}</span><span style="color:{MUTED}">{d}</span><span style="margin-left:auto;color:{FAINT};font-size:12px">{w}</span></div>'
                                     for i, (icn, c, t, d, w) in enumerate(ev)), right=f'<span style="color:{MUTED};font-size:12px">Activity</span>', pad='6px 20px 8px')
    refused = (f'<div style="display:flex;gap:14px;align-items:center;padding:14px 14px 14px 16px;border-radius:12px;border:1px solid {LINE};background:rgba(255,255,255,.018);{SHADOW}">'
               f'<span style="width:34px;height:34px;border-radius:99px;background:rgba(226,163,54,.12);display:flex;align-items:center;justify-content:center;flex-shrink:0">{ic(P["ban"], 15, "#e9b45a", 1.8)}</span>'
               f'<div style="display:flex;flex-direction:column;gap:3px;min-width:0"><span style="color:{INK};font-weight:500">A deploy was refused<span style="color:{FAINT};font-weight:400"> · 14 min ago</span></span>'
               f'<span style="color:{MUTED}">worker in Cold Chain would be the team\'s 4th app, and Lahore Transit may run 3 at once.</span></div>'
               f'<span style="margin-left:auto;display:flex;gap:8px;flex-shrink:0">{btn("See the deploy")}{btn("Ask for more", True)}</span></div>')
    body = f'''<div style="flex:1;overflow:hidden;padding:24px 28px;display:flex;flex-direction:column;gap:14px">
      {page_title('Usage', 'What Lahore Transit\'s apps use, against the team\'s limits.', seg(['Now', '30 days'], 'Now'))}
      {refused}
      <div style="display:grid;grid-template-columns:repeat(4,1fr);gap:12px">{stats}</div>
      <div style="display:grid;grid-template-columns:minmax(0,1fr) 330px;gap:12px;align-items:start">
        <div style="display:flex;flex-direction:column;gap:12px;min-width:0">{apps}{events}</div>
        <div style="display:flex;flex-direction:column;gap:12px">{chart}{limits}</div>
      </div>
    </div>'''
    return board('6E · Team usage and limits', team_side('Usage', ('LT', TEAL, 'Lahore Transit', '')), plain_pane(['Lahore Transit', 'Usage'], body, lbl='Usage'))


# --- 6F · A team's limits (super admin) -------------------------------------------------------------------

def admin_side():
    return f'''<aside style="width:236px;flex-shrink:0;display:flex;flex-direction:column;gap:1px;padding:0 0 2px">
    {team_head('FL', TEAM, 'Floor', 'Admin')}
    {SEARCH}
    {nav_row('Overview', 'home')}{nav_row('Server', 'server')}{nav_row('Gateway', 'globe')}{nav_row('Accounts', 'users')}
    <div style="position:relative;display:flex;flex-direction:column;gap:1px;margin:1px 0 3px"><span style="position:absolute;left:20px;top:4px;bottom:4px;width:1px;background:rgba(255,255,255,.07)"></span>
      {nav_row('People', None, child=True)}{nav_row('Teams', None, True, child=True)}{nav_row('Early access', None, child=True, badge='4')}</div>
    {nav_row('Backups', 'data')}{nav_row('Watch', 'watch')}{nav_row('Audit log', 'docs')}{nav_row('Settings', 'settings')}
    {foot('')}
  </aside>'''


def team_admin():
    def srow(title, desc, ctrl, last=False):
        return (f'<div style="display:grid;grid-template-columns:minmax(0,1fr) auto;gap:24px;align-items:center;padding:13px 0;{"" if last else "border-bottom:1px solid rgba(255,255,255,.04)"}">'
                f'<div style="display:flex;flex-direction:column;gap:3px;min-width:0"><span style="color:{TEXT};font-weight:500">{title}</span><span style="color:{FAINT};font-size:12px;line-height:1.45">{desc}</span></div>'
                f'<div style="display:flex;justify-content:flex-end;align-items:center;gap:10px">{ctrl}</div></div>')

    def inp(val, unit, custom):
        reset = f'<span style="color:{MUTED};font-size:12px;display:flex;align-items:center;gap:4px">{ic(P["reboot"], 12, MUTED)}Reset</span>' if custom else f'<span style="color:{FAINT};font-size:12px">Default</span>'
        return (reset + f'<div style="width:150px;height:34px;display:flex;align-items:center;padding:0 10px;border-radius:8px;border:1px solid {"rgba(76,195,138,.45)" if custom else "rgba(255,255,255,.1)"};'
                f'background:rgba(255,255,255,.025);{"box-shadow:0 0 0 3px rgba(76,195,138,.1)" if custom else ""}"><span class="n" style="color:{INK}">{val}</span><span style="margin-left:auto;color:{FAINT};font-size:12px">{unit}</span></div>')
    runtime = (f'<span style="height:34px;display:flex;align-items:center;gap:8px;padding:0 12px;border-radius:8px;border:1px solid {LINE};background:rgba(255,255,255,.02);color:{TEXT}">'
               f'{ic(P["lock"], 13, GREEN)}gVisor<span style="color:{FAINT};font-size:12px">every app</span></span>')
    form = panel('App limits', srow('Apps at once', 'Apps and workers running across all of the team\'s projects. Default 3.', inp('5', 'apps', True))
                 + srow('Memory, all apps', 'The memory caps of every app, added up. Default 1,024 MB.', inp('2,048', 'MB', True))
                 + srow('CPU, all apps', 'The CPU caps of every app, added up.', inp('2', 'cores', False))
                 + srow('Runtime', 'Each app gets its own kernel. The same for every team on this server.', runtime)
                 + srow('Outbound', 'Port 25 and cloud metadata are always blocked.', seg(['Anywhere', 'Only listed hosts'], 'Anywhere'), True),
                 desc='Checked on every deploy. Apps already running keep going.', right=f'<span class="mono" style="color:{FAINT};font-size:11.5px">PUT /v1/orgs/lahore-transit/app-limits</span>',
                 foot=f'<span style="color:{MUTED};font-size:12.5px;display:flex;align-items:center;gap:6px">{ic(P["watch"], 13, MUTED)}2 unsaved changes</span><span style="margin-left:auto;display:flex;gap:8px">{btn("Discard")}{btn("Save limits", True)}</span>',
                 pad='4px 20px 6px')
    spike = [22, 26, 24, 30, 28, 25, 34, 32, 27, 26, 24, 28, 33, 38, 36, 31, 120, 104, 36, 29, 26, 24, 27, 30]
    out = panel('Outbound, last 24 h', area(spike, 318, 96, 'o1', GREEN, maxv=130)
                + f'<div style="display:flex;color:{FAINT};font-size:11.5px;margin-top:8px"><span>9 pm yesterday</span><span style="margin-left:auto">now</span></div>'
                + f'<div style="margin-top:14px;padding-top:12px;border-top:1px solid {LINE};display:flex;align-items:center;gap:8px;color:{MUTED};font-size:12.5px"><span style="width:7px;height:7px;border-radius:99px;background:{AMBER}"></span>Spike at 1 pm: bus-api sent 610 MB in an hour</div>',
                right=f'<span class="n" style="color:{INK};font-weight:600;font-size:15px">1.4 GB</span>', pad='12px 20px 16px')
    blocked = [('bus-api', 'mail, port 25', 'mx.example.net:25', '12'), ('bus-api', 'floord internal port', '127.0.0.1:8080', '3'),
               ('alerts', 'the MQTT broker', '127.0.0.1:1883', '2'), ('cold-api', 'cloud metadata', '169.254.169.254', '1')]
    bl = ''.join(f'<div style="display:flex;align-items:center;gap:10px;height:46px;{"border-top:1px solid rgba(255,255,255,.04)" if i else ""}">'
                 f'<span style="width:26px;height:26px;border-radius:8px;background:rgba(229,72,77,.1);display:flex;align-items:center;justify-content:center;flex-shrink:0">{ic(P["ban"], 13, RED, 1.8)}</span>'
                 f'<span style="display:flex;flex-direction:column;min-width:0"><span style="color:{TEXT}"><span style="color:{INK};font-weight:500">{a}</span> to {w}</span><span class="mono" style="color:{FAINT};font-size:11.5px">{t}</span></span>'
                 f'<span class="n" style="margin-left:auto;color:{SOFT}">{n}×</span></div>' for i, (a, w, t, n) in enumerate(blocked))
    blk = panel('Blocked by the firewall', bl, right=f'<span style="color:{FAINT};font-size:12px">Today</span>', pad='6px 20px 8px')
    stats = (stat('Apps', 'deploys', '3', 'of 5', '2 projects', 60)
             + stat('Memory', 'gauge', '768', 'of 2,048 MB', 'Caps added up', 37)
             + stat('CPU', 'sliders', '1.5', 'of 2 cores', 'Caps added up', 75, AMBER)
             + stat('Blocked today', 'ban', '18', 'connections', 'Mostly mail on port 25', tag=badge('+12', 'red', False)))
    header = (f'<div style="display:flex;align-items:center;gap:14px">{tile("LT", TEAL, 44, 12, 16)}<div style="display:flex;flex-direction:column;gap:4px"><span style="display:flex;align-items:center;gap:10px;color:{INK};font-size:22px;font-weight:600;letter-spacing:-.025em">Lahore Transit{badge("Early access", "violet", False)}</span>'
              f'<span style="color:{MUTED}">2 projects · 5 people · approved Dec 6 by Ali Hussnain</span></div><span style="margin-left:auto;display:flex;gap:8px">{btn("Open as the team")}{btn("Suspend team", danger=True)}</span></div>')
    body = f'''<div style="flex:1;overflow:hidden;padding:24px 28px;display:flex;flex-direction:column;gap:18px">
      {header}
      {utabs(['Overview', ('People', '5'), ('Projects', '2'), 'Limits', 'Activity'], 'Limits')}
      <div style="display:grid;grid-template-columns:repeat(4,1fr);gap:12px">{stats}</div>
      <div style="display:grid;grid-template-columns:minmax(0,1fr) 360px;gap:12px;align-items:start">
        {form}
        <div style="display:flex;flex-direction:column;gap:12px">{out}{blk}</div>
      </div>
    </div>'''
    return board('6F · A team’s limits, for super admins', admin_side(), plain_pane(['Accounts', 'Teams', 'Lahore Transit'], body, lbl='Team'))


# --- 6G · An app's sandbox --------------------------------------------------------------------------------

def app_sandbox():
    reach = [(True, 'Its database', 'bus_app on Postgres, database bus', 'data'),
             (True, 'Its cache', 'Valkey, keys bus:*', 'data'),
             (True, 'Floor’s engine', 'The link socket, for framework calls', 'link'),
             (True, 'The internet', 'api.github.com, maps.googleapis.com (floor.toml outbound)', 'globe'),
             (False, 'Floor’s other services', 'floord’s internal port, the broker, MediaMTX, Garage, other apps', 'server'),
             (False, 'Mail servers on port 25', 'Send mail through Messages or your provider on 587', 'mail'),
             (False, 'The cloud’s metadata service', '169.254.169.254 hands out the server’s credentials', 'cloud')]
    rh = ''.join(f'<div style="display:flex;align-items:center;gap:12px;height:50px;{"border-top:1px solid rgba(255,255,255,.04)" if i else ""}">'
                 f'<span style="width:28px;height:28px;border-radius:8px;display:flex;align-items:center;justify-content:center;flex-shrink:0;background:{"rgba(76,195,138,.1)" if ok else "rgba(229,72,77,.1)"}">{ic(P[icon], 14, GREEN if ok else RED)}</span>'
                 f'<div style="display:flex;flex-direction:column;gap:1px;min-width:0"><span style="color:{INK}">{t}</span><span style="color:{FAINT};font-size:12px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{d}</span></div>'
                 f'<span style="margin-left:auto">{badge("Allowed", "green") if ok else badge("Blocked", "red")}</span></div>' for i, (ok, t, d, icon) in enumerate(reach))
    reach_card = panel('What bus-api can reach', rh, desc='Everything else on this server is closed to it.', right=f'<span style="color:{MUTED};font-size:12px">7 blocked today</span>', pad='6px 20px 8px')
    iso = panel('Isolation', kv([('Kernel', 'gVisor, its own'), ('User', 'A throwaway user'), ('Files', '/app read-only'), ('/tmp', 'In memory, counts to the cap'), ('Logs', '10,000 lines per 30 s')]),
                right=badge('Default for every app', 'green'), pad='6px 20px 8px')
    toml = panel('floor.toml', f'<pre class="mono" style="margin:0;line-height:1.7;color:{SOFT};white-space:pre;font-size:12px"><span style="color:{FAINT}">[[apps]]</span>\nname = <span style="color:#86c79b">"bus-api"</span>\nmemory_mb = <span style="color:#e9b45a">512</span>\ncpu = <span style="color:#e9b45a">1</span>\noutbound = [<span style="color:#86c79b">"api.github.com"</span>,\n  <span style="color:#86c79b">"maps.googleapis.com"</span>]</pre>',
                 right=f'<span class="mono" style="color:{FAINT};font-size:12px">9b33d07</span>', pad='10px 20px 14px')
    mem = [180, 190, 186, 200, 196, 205, 199, 210, 214, 208, 212, 212]
    stats = (stat('Runtime', 'lock', 'gVisor', '', 'Its own kernel', tag=badge('Isolated', 'green'))
             + stat('Memory', 'gauge', '212', 'of 512 MB', '/tmp holds 12 MB of it', 41)
             + stat('CPU', 'sliders', '0.3', 'of 1 core', 'Last 5 minutes', 30)
             + stat('Blocked today', 'ban', '7', 'connections', '5 to port 25, 2 to the broker', tag=badge('Firewall', 'red', False)))
    header = (f'<div style="display:flex;align-items:center;gap:12px"><span style="color:{INK};font-size:22px;font-weight:600;letter-spacing:-.025em">bus-api</span>{badge("Ready", "green")}{chip("production")}'
              f'<span class="mono" style="color:{FAINT};font-size:12px">9b33d07 · Retry depot sync on 503</span><span style="margin-left:auto;display:flex;gap:8px">{btn("Roll back")}{btn("Redeploy")}</span></div>')
    body = f'''<div style="flex:1;overflow:hidden;padding:24px 28px;display:flex;flex-direction:column;gap:18px">
      {header}
      {utabs(['Overview', 'Logs', 'Sandbox', 'Variables', 'History'], 'Sandbox')}
      <div style="display:grid;grid-template-columns:repeat(4,1fr);gap:12px">{stats}</div>
      <div style="display:grid;grid-template-columns:minmax(0,1fr) 360px;gap:12px;align-items:start">
        {reach_card}
        <div style="display:flex;flex-direction:column;gap:12px">{iso}{toml}</div>
      </div>
    </div>'''
    del mem
    return board('6G · An app’s sandbox', project_sidebar(['Cameras'], 'Deploys', 'cams', ('LT', TEAL, 'Lahore Transit', '')),
                 pane(['Deploys', 'bus-api'], body, project=('BD', TEAL, 'Bus Depot'), lbl='Deployment'))


# --- 6H · Loading: a page --------------------------------------------------------------------------------

def loading_page():
    def sk_stat():
        return panel('', f'<div style="display:flex;align-items:center;gap:8px;height:22px">{sk("14px", 14, 4)}{sk("70px")}</div>'
                     f'<div style="margin-top:12px">{sk("96px", 24, 6)}</div><div style="margin-top:16px">{sk("100%", 4, 99)}</div><div style="margin-top:12px">{sk("60%", 8)}</div>', pad='14px 18px 16px')
    row = lambda: (f'<div style="display:grid;grid-template-columns:minmax(0,1.6fr) 1.3fr .6fr .9fr 1.1fr;align-items:center;column-gap:14px;height:48px;border-top:1px solid rgba(255,255,255,.04)">'
                   f'<span style="display:flex;align-items:center;gap:10px">{sk("8px", 8, 3)}<span style="display:flex;flex-direction:column;gap:6px">{sk("90px")}{sk("120px", 8)}</span></span>'
                   f'{sk("80%", 6, 99)}{sk("30px")}{sk("64px", 20, 99)}<span style="display:flex;flex-direction:column;gap:6px">{sk("60px", 8)}{sk("44px", 8)}</span></div>')
    apps = panel('Memory by app', f'{sk("100%", 12, 6)}<div style="display:flex;gap:18px;margin-top:12px">{sk("80px", 8)}{sk("70px", 8)}{sk("90px", 8)}</div>'
                 f'<div style="height:34px;margin-top:16px;display:grid;grid-template-columns:minmax(0,1.6fr) 1.3fr .6fr .9fr 1.1fr;align-items:center;column-gap:14px">'
                 + ''.join(f'<span style="color:{FAINT};font-size:12px">{h}</span>' for h in ['App', 'Memory cap', 'CPU', 'State', 'Last deploy']) + f'</div>{row()}{row()}{row()}',
                 desc='Each app\'s memory cap against the team\'s limit.', pad='16px 20px 6px')
    bars = ''.join(sk('100%', h, 3, 'align-self:flex-end') for h in [30, 36, 34, 42, 48, 46, 52, 58, 56, 62, 70, 68, 74, 72, 78, 80])
    chart = panel('Memory, last 30 days', f'<div style="height:120px;display:grid;grid-template-columns:repeat(16,1fr);gap:4px;align-items:end">{bars}</div>'
                  f'<div style="display:flex;justify-content:space-between;margin-top:10px">{sk("40px", 8)}{sk("30px", 8)}</div>', pad='14px 20px 16px')
    limits = panel('Your limits', ''.join(f'<div style="height:36px;display:flex;align-items:center;{"border-bottom:1px solid rgba(255,255,255,.04)" if i < 4 else ""}"><span style="color:{MUTED}">{k}</span><span style="margin-left:auto">{sk(w)}</span></div>'
                                          for i, (k, w) in enumerate([('Apps at once', '20px'), ('Memory, all apps', '64px'), ('CPU, all apps', '48px'), ('One app, at most', '110px'), ('Runtime', '48px')])), pad='6px 20px 8px')
    evs = panel('Events', ''.join(f'<div style="display:flex;align-items:center;gap:12px;height:44px;{"border-top:1px solid rgba(255,255,255,.04)" if i else ""}">{sk("26px", 26, 8)}{sk(w)}{sk("180px", 8)}<span style="margin-left:auto">{sk("54px", 8)}</span></div>'
                                  for i, w in enumerate(['110px', '96px', '130px'])), pad='6px 20px 8px')
    note = (f'<div style="display:none;position:absolute;right:20px;bottom:20px;width:300px;padding:14px 16px;border-radius:12px;background:#17181a;border:1px solid rgba(255,255,255,.09);box-shadow:0 20px 50px -20px rgba(0,0,0,.8);z-index:3">'
            f'<span style="color:{INK};font-weight:600">How loading looks</span><ul style="margin:8px 0 0;padding-left:16px;color:{MUTED};line-height:1.6;font-size:12.5px">'
            f'<li>Titles, labels and table headers show at once. Only the numbers shimmer.</li><li>Skeletons match the real layout, so nothing jumps when data lands.</li>'
            f'<li>Under 300 ms, no skeleton at all. After 10 s, a retry line.</li></ul></div>')
    body = f'''{SK_STYLE}<div style="flex:1;overflow:hidden;padding:26px 28px;display:flex;flex-direction:column;gap:16px">
      {page_title('Usage', 'What Lahore Transit\'s apps use, against the team\'s limits.', seg(['Now', '30 days'], 'Now'))}
      <div style="display:grid;grid-template-columns:repeat(4,1fr);gap:12px">{sk_stat()}{sk_stat()}{sk_stat()}{sk_stat()}</div>
      <div style="display:grid;grid-template-columns:minmax(0,1fr) 330px;gap:12px;align-items:start">
        <div style="display:flex;flex-direction:column;gap:12px;min-width:0">{apps}{evs}</div>
        <div style="display:flex;flex-direction:column;gap:12px">{chart}{limits}</div>
      </div>
    </div>'''
    return board('6H · Loading: a page', team_side('Usage', ('LT', TEAL, 'Lahore Transit', '')), plain_pane(['Lahore Transit', 'Usage'], body, lbl='Usage'))


# --- 6I · Loading: list and detail ------------------------------------------------------------------------

def loading_split():
    def lrow(i):
        w1 = ['110px', '90px', '120px', '100px', '84px', '116px', '96px', '106px', '92px', '112px', '88px', '104px'][i]
        return (f'<div style="height:52px;display:flex;align-items:center;gap:12px;padding:0 16px;border-bottom:1px solid rgba(255,255,255,.035)">'
                f'{sk("28px", 28, 8)}<span style="display:flex;flex-direction:column;gap:7px;flex:1">{sk(w1)}{sk("70%", 8)}</span>{sk("52px", 20, 99)}</div>')
    lst = f'''<section aria-label="Devices" style="width:380px;flex-shrink:0;border-radius:12px;background:#101112;border:1px solid {LINE};display:flex;flex-direction:column;overflow:hidden">
      <div style="height:52px;display:flex;align-items:center;gap:8px;padding:0 12px 0 12px;border-bottom:1px solid rgba(255,255,255,.05)">
        <span style="height:30px;display:flex;align-items:center;gap:8px;padding:0 8px 0 6px;border:1px solid rgba(255,255,255,.1);border-radius:8px;background:rgba(255,255,255,.06);color:{INK};font-weight:500;white-space:nowrap">{tile('SL', ORANGE)}Street Lights{UPDOWN}</span>
        <span style="color:#3a3d43;font-size:16px">/</span><span style="color:{INK};font-weight:500">Devices</span>{sk("18px", 12, 4)}</div>
      <div style="height:44px;display:flex;align-items:center;gap:6px;padding:0 12px;border-bottom:1px solid rgba(255,255,255,.05)">{pill('All', True)}{pill('Online')}{pill('Waiting')}{pill('Offline')}</div>
      {''.join(lrow(i) for i in range(12))}
    </section>'''
    chips = ''.join(sk(w, 24, 99) for w in ['92px', '120px', '80px', '104px'])
    bars = ''.join(sk('100%', h, 3, 'align-self:flex-end') for h in [40, 52, 46, 60, 58, 70, 64, 76, 72, 80, 78, 86, 82, 90, 88, 84, 92, 96, 90, 98])
    detail = f'''<section aria-label="Device" style="flex:1;min-width:0;border-radius:12px;background:#101112;border:1px solid {LINE};display:flex;flex-direction:column;overflow:hidden">
      <div style="height:52px;display:flex;align-items:center;gap:10px;padding:0 16px;border-bottom:1px solid rgba(255,255,255,.05)">{sk("120px", 12)}<span style="margin-left:auto;display:flex;gap:8px">{sk("84px", 28, 99)}{sk("96px", 28, 99)}</span></div>
      <div style="padding:24px 28px;display:flex;flex-direction:column;gap:18px">
        <div style="display:flex;align-items:center;gap:14px">{sk("44px", 44, 12)}<span style="display:flex;flex-direction:column;gap:9px">{sk("180px", 16, 6)}{sk("260px", 9)}</span></div>
        <div style="display:flex;gap:8px">{chips}</div>
        {utabs(['Overview', 'Telemetry', 'Config', 'Commands', 'Logs'], 'Overview')}
        <div style="display:grid;grid-template-columns:repeat(3,1fr);gap:12px">{''.join(panel('', f'{sk("70px")}<div style="margin-top:12px">{sk("90px", 22, 6)}</div><div style="margin-top:12px">{sk("60%", 8)}</div>', pad='14px 18px 16px') for _ in range(3))}</div>
        {panel('Telemetry, last 24 h', f'<div style="height:130px;display:grid;grid-template-columns:repeat(20,1fr);gap:5px;align-items:end">{bars}</div>', right=sk('120px', 24, 99), pad='14px 20px 16px')}
        <div style="display:grid;grid-template-columns:minmax(0,1fr) 320px;gap:12px">
          {panel('Recent commands', ''.join(f'<div style="display:flex;align-items:center;gap:12px;height:42px;{"border-top:1px solid rgba(255,255,255,.04)" if i else ""}">{sk(w)}{sk("90px", 8)}<span style="margin-left:auto;display:flex;gap:12px">{sk("60px", 20, 99)}{sk("44px", 8)}</span></div>' for i, w in enumerate(['120px', '96px', '140px'])), pad='6px 20px 8px')}
          {panel('Config', ''.join(f'<div style="display:flex;align-items:center;height:42px;{"border-top:1px solid rgba(255,255,255,.04)" if i else ""}"><span style="color:{MUTED}">{k}</span><span style="margin-left:auto">{sk(w)}</span></div>' for i, (k, w) in enumerate([('Dim at', '60px'), ('Report every', '40px'), ('Firmware', '72px')])), pad='6px 20px 8px')}
        </div>
      </div>
    </section>'''
    return board('6I · Loading: list and detail', project_sidebar(['Devices', 'Releases'], 'Devices', 'fleet'), SK_STYLE + lst + detail)


# --- 6J · Empty: a project's first deploy -------------------------------------------------------------------

def halo(icon, color, size=48):
    return (f'<span style="width:{size}px;height:{size}px;border-radius:14px;background:rgba(255,255,255,.05);border:1px solid rgba(255,255,255,.09);display:flex;align-items:center;justify-content:center;flex-shrink:0;'
            f'box-shadow:0 0 0 10px rgba(255,255,255,.022),0 0 0 22px rgba(255,255,255,.012)">{ic(P[icon], int(size * .46), color, 1.6)}</span>')


def empty_deploys():
    def way(icon, color, title, desc, inner, primary=False):
        bd = 'border:1px solid rgba(76,195,138,.3);background:linear-gradient(180deg,rgba(76,195,138,.06),rgba(76,195,138,0) 60%),rgba(255,255,255,.018)' if primary else f'border:1px solid {LINE};background:rgba(255,255,255,.018)'
        return (f'<div style="border-radius:12px;{bd};{SHADOW};padding:18px;display:flex;flex-direction:column;gap:12px">'
                f'<div style="display:flex;align-items:center;gap:10px">{icon_tile(icon, color, 32)}<span style="color:{INK};font-weight:600;font-size:14px">{title}</span>{badge("Recommended", "green", False) if primary else ""}</div>'
                f'<span style="color:{MUTED};line-height:1.5">{desc}</span><div style="margin-top:auto">{inner}</div></div>')
    cli = (f'<div class="mono" style="border-radius:9px;background:#08090a;border:1px solid {LINE};padding:10px 12px;font-size:12px;line-height:1.7;color:{SOFT}">'
           f'<span style="color:{FAINT}">$</span> npm i -g usefloor<br><span style="color:{FAINT}">$</span> floor deploy visitor-passes</div>')
    ways = (way('code', GREEN, 'Connect GitHub', 'Pick a repository. Floor deploys every push to main and gives each pull request a preview.', btn('Connect a repository', True, 'link'), True)
            + way('term', SOFT, 'Deploy from the CLI', 'Run one command in your project folder. Good for a first try.', cli)
            + way('box', VIOLET, 'Start from an example', 'A Hono API with sign-in and a database table, ready to change.', btn('Browse examples', icon='right')))
    grow = lambda o: (f'<div style="height:52px;display:flex;align-items:center;gap:12px;padding:0 16px;border-top:1px solid rgba(255,255,255,.035);opacity:{o}">'
                      f'{ghost("8px", 8, 99)}{ghost("110px")}{ghost("70px", 8)}<span style="margin-left:auto;display:flex;gap:12px">{ghost("60px", 8)}{ghost("40px", 8)}</span></div>')
    preview = (f'<div style="position:relative;border:1px dashed rgba(255,255,255,.1);border-radius:12px;overflow:hidden">'
               f'<div style="height:40px;display:flex;align-items:center;gap:20px;padding:0 16px;color:{FAINT};font-size:12px">Deploy<span style="margin-left:90px">Branch</span><span style="margin-left:auto">When</span></div>'
               f'{grow(1)}{grow(.65)}{grow(.4)}{grow(.2)}'
               f'<div style="position:absolute;inset:40px 0 0;display:flex;align-items:center;justify-content:center"><span style="padding:6px 12px;border-radius:99px;background:#101112;border:1px solid {LINE};color:{MUTED};font-size:12px">Your deploys show up here</span></div></div>')
    steps = [('code', 'Build', 'From your repo or folder'), ('lock', 'Sandbox', 'gVisor, its own kernel'), ('watch', 'Health check', 'Waits for it to answer'), ('globe', 'Live', 'visitor-passes.yarrel.io')]
    flow = ('<div style="display:flex;align-items:center;gap:10px">' + f'<span style="display:flex">{ic(P["right"], 14, "#3a3d43", 2)}</span>'.join(
        f'<div style="flex:1;display:flex;align-items:center;gap:10px;height:54px;padding:0 14px;border-radius:12px;border:1px solid {LINE};background:rgba(255,255,255,.012)">{icon_tile(i, SOFT, 28)}'
        f'<span style="display:flex;flex-direction:column;gap:1px"><span style="color:{TEXT};font-weight:500">{t}</span><span style="color:{FAINT};font-size:12px">{d}</span></span></div>' for i, t, d in steps) + '</div>')
    body = f'''<div style="flex:1;overflow:hidden;padding:44px 48px 28px;display:flex;flex-direction:column;gap:30px">
      <div style="display:flex;align-items:center;gap:30px;padding-left:22px">{halo('deploys', GREEN, 56)}
        <div style="display:flex;flex-direction:column;gap:8px"><span style="color:{INK};font-size:24px;font-weight:600;letter-spacing:-.025em">Ship the first deploy of Visitor Passes</span>
        <span style="color:{MUTED};font-size:14px;line-height:1.55;max-width:640px">Floor builds your code, runs it in its own sandbox and puts it on visitor-passes.yarrel.io. Pick one way to start. You can add the others later.</span></div></div>
      <div style="display:grid;grid-template-columns:repeat(3,1fr);gap:14px">{ways}</div>
      {flow}
      {preview}
    </div>'''
    return board('6J · Empty: the first deploy', project_sidebar([], 'Deploys', 'web'),
                 pane(['Deploys'], body, project=('VP', 'linear-gradient(140deg,#7d87e8,#5e6ad2)', 'Visitor Passes'), lbl='Deploys'))


# --- 6K · Empty states, one sheet ----------------------------------------------------------------------------

def empty_sheet():
    def cell(tag, icon, color, title, desc, actions, extra=''):
        return (f'<div style="border:1px solid {LINE};border-radius:14px;background:#101112;{SHADOW};display:flex;flex-direction:column;overflow:hidden">'
                f'<div style="height:40px;display:flex;align-items:center;padding:0 16px;border-bottom:1px solid rgba(255,255,255,.05);color:{MUTED};font-size:12px">{tag}</div>'
                f'<div style="flex:1;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:12px;padding:24px 28px;text-align:center">'
                f'<div style="margin-bottom:10px">{halo(icon, color, 44)}</div>'
                f'<span style="color:{INK};font-weight:600;font-size:15px;letter-spacing:-.01em">{title}</span>'
                f'<span style="color:{MUTED};line-height:1.55;max-width:300px">{desc}</span>{extra}'
                f'<div style="display:flex;gap:8px;margin-top:4px">{actions}</div></div></div>')
    code = f'<span class="mono" style="height:30px;display:flex;align-items:center;gap:8px;padding:0 10px;border-radius:8px;background:#08090a;border:1px solid {LINE};color:{SOFT};font-size:12px">KX7-42Q-PL9 {ic(P["docs"], 12, FAINT)}</span>'
    cells = (cell('Projects · a new team', 'grid', GREEN, 'No projects yet', 'A project is one backend for one product: devices, database, sign-in and deploys.', btn('New project', True, 'plus') + btn('Import from GitHub', icon='code'))
             + cell('Devices · nothing claimed', 'fleet', GREEN, 'Bring your first device online', 'Print this claim code on the box. The device claims itself, and you approve it here.', btn('New claim code', True, 'plus') + btn('Simulate one', icon='term'), code)
             + cell('Search · no results', 'search', SOFT, 'Nothing matches “SL-GW-09”', 'Try a hardware ID, a device name or a tag. Offline devices are searched too.', btn('Clear search') + btn('Search all projects', icon='search'))
             + cell('Releases · none yet', 'release', VIOLET, 'No releases yet', 'Upload signed firmware or a model, then roll it out in rings of 5%, 25% and 100%.', btn('Upload a release', True, 'up') + btn('How signing works', icon='docs'))
             + cell('Firewall · all quiet', 'shield', GREEN, 'Nothing blocked today', 'bus-api only reached its database, its cache and the hosts in floor.toml.', btn('See the rules', icon='shield'))
             + cell('Logs · waiting', 'term', SOFT, 'Waiting for the first line', 'bus-api is running but hasn\'t written anything yet. New lines stream in live.', f'<span style="display:flex;align-items:center;gap:8px;color:{MUTED};font-size:12.5px"><span style="width:7px;height:7px;border-radius:99px;background:{GREEN};box-shadow:0 0 0 3px rgba(76,195,138,.18)"></span>Live</span>'))
    rules = ''.join(f'<span style="display:flex;align-items:center;gap:8px;color:{MUTED}">{ic(P["check"], 13, GREEN, 2.2)}{r}</span>' for r in
                    ['Say what goes here and why it is empty', 'One primary action, at most one more', 'No sad faces, no dead ends', 'A filter that hides everything says so, and offers to clear it'])
    return head('6K · Empty states') + f'''<div style="{ROOT_STYLE};flex-direction:column;gap:22px;padding:36px 40px;background:#0b0c0d">
  <div style="display:flex;align-items:flex-end;gap:24px"><div style="display:flex;flex-direction:column;gap:8px">
    <div style="display:flex;align-items:center;gap:12px">{MARK.replace('width="18" height="18"', 'width="24" height="24"')}<span style="color:{INK};font-size:22px;font-weight:600;letter-spacing:-.02em">Empty states</span></div>
    <div style="display:flex;gap:22px;font-size:12.5px">{rules}</div></div></div>
  <div style="flex:1;display:grid;grid-template-columns:repeat(3,1fr);grid-template-rows:1fr 1fr;gap:16px;min-height:0">{cells}</div>
</div>
''' + tail()


BOARDS = {
    'R6-NewProject': new_project, 'R6-NewTemplate': lambda: new_project('template'),
    'R6-Usage': team_usage, 'R6-TeamLimits': team_admin, 'R6-Sandbox': app_sandbox,
    'R6-LoadingPage': loading_page, 'R6-LoadingSplit': loading_split, 'R6-EmptyDeploys': empty_deploys, 'R6-EmptyStates': empty_sheet,
}

if __name__ == '__main__':
    only = sys.argv[1:]
    for name, fn in BOARDS.items():
        if only and name not in only:
            continue
        html = fn()
        open(os.path.join(OUT, name + '.dc.html'), 'w').write(forest(html))
        open(os.path.join(OUT, name + '-Light.dc.html'), 'w').write(light(html).replace('<title>6', '<title>Light · 6'))
    print('ok')
