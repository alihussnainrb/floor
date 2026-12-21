"""Round 10 · Production: the key screens rebuilt on the Floor design system.

Every board links the design system's copy on the canvas (ds/floor/tokens.css, ds/floor/components/bundle.css)
and r10/r10.css, which only places the components. Text uses the system's type classes and fl-* components.
"""
import json
import math
import os
import sys

sys.path.insert(0, '/home/user/ds/gen')
from fl import icon, lockup, mark  # noqa: E402

OUT = '/home/user/canvas/project'
BOARDS = []  # (file, title, w, h, kind)


# ---------------------------------------------------------------- document
def doc(title, body, w=1440, h=900):
    return f'''<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>{title}</title>
<script src="./support.js"></script>
<link rel="stylesheet" href="ds/floor/tokens.css">
<link rel="stylesheet" href="ds/floor/components/bundle.css">
<link rel="stylesheet" href="r10/r10.css">
</head>
<body>
<x-dc>
<helmet><style>body{{margin:0}}</style></helmet>
{body}
</x-dc>
<script type="text/x-dc" data-dc-script data-props='{{"$preview":{{"width":{w},"height":{h}}}}}'>
class Component extends DCLogic {{
  renderVals() {{ return {{}}; }}
}}
</script>
</body>
</html>
'''


def I(name, size=16, cls='', style='', label=None, stroke=1.75):
    return icon(name, size=size, stroke=stroke, cls=cls, style=style, label=label)


def keys(*ks):
    return '<span class="fl-keys" aria-hidden="true">' + ''.join(f'<kbd class="fl-kbd">{k}</kbd>' for k in ks) + '</span>'


BRANDS = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'brands.json')))


def logo(slug, size=16, label=None):
    """A real brand mark for an external service (Simple Icons, or the console's own provider assets)."""
    b = BRANDS[slug]
    a = f' role="img" aria-label="{label}"' if label else ' aria-hidden="true"'
    return f'<svg class="r10-logo" width="{size}" height="{size}" viewBox="{b["viewBox"]}"{a} focusable="false">{b["body"]}</svg>'


def logo_tile(slug, size=18):
    return f'<span class="r10-logotile">{logo(slug, size)}</span>'


def brand_cell(slug, text, size=14):
    return f'<span class="r10-brandcell">{logo(slug, size)}<span>{text}</span></span>'


def btn(label, kind='secondary', size='', ic=None, href=None, extra='', aria=None, end='', lg=None):
    cls = f'fl-btn fl-btn--{kind}' + (f' fl-btn--{size}' if size else '')
    inner = (logo(lg) if lg else I(ic) if ic else '') + (f'<span>{label}</span>' if label else '') + end
    a = f' aria-label="{aria}"' if aria else ''
    if href:
        return f'<a class="{cls}" href="{href}"{a}{extra}>{inner}</a>'
    return f'<button type="button" class="{cls}"{a}{extra}>{inner}</button>'


def badge(text, tone='neutral', dot=None, ic=None):
    d = f'<span class="fl-dot fl-dot--sm fl-dot--{dot}" aria-hidden="true"></span>' if dot else ''
    return f'<span class="fl-badge fl-badge--{tone}">{d}{I(ic, 12) if ic else ""}{text}</span>'


def chip_icon(name, tone=''):
    t = f' fl-chip-icon--{tone}' if tone else ''
    return f'<span class="fl-chip-icon{t}" aria-hidden="true">{I(name)}</span>'


# ---------------------------------------------------------------- links between boards
class Theme:
    def __init__(self, light):
        self.light = light
        self.name = 'light' if light else 'dark'

    def link(self, board):
        return f'{board}{"-Light" if self.light else ""}.dc.html'


# ---------------------------------------------------------------- sidebar
PROJECT_NAV = [
    ('home', 'Home', 'house', [], 'R10-Home'),
    ('fleet', 'Fleet', 'cpu', [('Devices', 'R10-Devices', '5', 'waiting to join'), ('Map', 'R10-Map', None, None), ('Types', 'R10-Types', None, None),
                              ('Telemetry', 'R10-Telemetry', None, None), ('Releases', 'R10-Releases', None, None), ('Provisioning', 'R10-Provisioning', None, None),
                              ('Cameras', 'R10-Cameras', None, None)], None),
    ('code', 'Code', 'code', [('Deploys', 'R10-Deploys', None, None)], None),
    ('data', 'Data', 'database', [('Database and key-value', 'R10-Database', None, None), ('SQL editor', 'R10-Sql', None, None), ('Files', 'R10-Files', None, None), ('Queues and schedules', 'R10-Queues', None, None)], None),
    ('auth', 'Auth', 'key-round', [('Users', 'R10-Users', None, None), ('Organizations', 'R10-Orgs', None, None), ('Roles and permissions', 'R10-Roles', None, None),
                                  ('Sign-in methods', 'R10-Methods', None, None), ('Sign-ups and sessions', 'R10-Signups', None, None), ('Messages', 'R10-AuthMessages', None, None),
                                  ('Keys and URLs', 'R10-Keys', None, None)], None),
    ('messages', 'Messages', 'message-square', [('Providers', 'R10-Providers', None, None), ('Templates', 'R10-Templates', None, None), ('Message log', 'R10-MsgLog', None, None),
                                               ('Email domains', 'R10-EmailDomains', None, None), ('Webhooks', 'R10-Webhooks', None, None)], None),
    ('watch', 'Watch', 'activity', [('Logs', 'R10-Logs', None, None), ('Alerts', 'R10-Alerts', '2', 'open alerts'), ('Rules', 'R10-Rules', None, None)], None),
    ('settings', 'Settings', 'sliders-horizontal', [('General', 'R10-Settings', None, None), ('Environments', 'R10-Envs', None, None),
                                                   ('Variables and secrets', 'R10-Variables', None, None), ('Sign-in and access', 'R10-Access', None, None)], None),
]


def count(n, sr):
    return f'<span class="fl-nav__count">{n}<span class="fl-sr">, {sr}</span></span>'


def nav_tree(t, open_group, current):
    rows = []
    for gid, label, ic, items, board in PROJECT_NAV:
        if not items:
            cur = ' aria-current="page"' if current == label else ''
            rows.append(f'<a class="fl-nav__row" href="{t.link(board)}"{cur}>{I(ic, 15)}<span>{label}</span></a>')
            continue
        is_open = gid == open_group
        group_count = ''
        if not is_open:
            n = sum(int(c) for _, _, c, _ in items if c)
            if n:
                sr = next(s for _, _, c, s in items if c)
                group_count = count(n, sr)
        chev = I('chevron-right', 14, cls='fl-nav__chev')
        first = next((b for _, b, _, _ in items if b), None)
        href = t.link(first) if first else '#'
        rows.append(f'<a class="fl-nav__row{" is-open" if is_open else ""}" href="{href}" aria-expanded="{"true" if is_open else "false"}">'
                    f'{I(ic, 15)}<span>{label}</span>{group_count}{chev}</a>')
        if is_open:
            sub = []
            for it, b, c, sr in items:
                cur = ' aria-current="page"' if it == current else ''
                href = t.link(b) if b else '#'
                sub.append(f'<a class="fl-nav__row" href="{href}"{cur}><span>{it}</span>{count(c, sr) if c else ""}</a>')
            rows.append('<div class="fl-nav__sub">' + ''.join(sub) + '</div>')
    return '<nav class="fl-nav" aria-label="Street Lights">' + ''.join(rows) + '</nav>'


def side_top(team=None):
    ab, color, name, plan = team or ('Y', None, 'Yarrel', 'Paid')
    st = f' style="background:{color}"' if color else ''
    return (f'<div class="fl-side__top"><a class="fl-side__home" href="#" aria-label="Floor, all projects">{mark(18)}</a>'
            f'<span class="fl-side__slash" aria-hidden="true">/</span>'
            f'<button type="button" class="fl-team"><span class="fl-team-tile" aria-hidden="true"{st}>{ab}</span><span>{name}</span>'
            f'<span class="fl-team__plan">{plan}</span>{I("chevrons-up-down", 14)}</button></div>')


def search(t):
    return (f'<a class="fl-side__search" href="{t.link("R10-Command")}">{I("search", 14)}<span>Search or run…</span>'
            f'{keys("⌘", "K")}</a>')


def side_foot(env=True, me=None):
    av, who, role = me or ('A', 'Ali', 'Owner')
    envcard = ''
    if env:
        strip = ''.join('<span></span>' for _ in range(6)) + '<span class="is-waiting"></span><span class="is-offline"></span>'
        envcard = (f'<div class="fl-envcard"><div class="fl-envcard__row"><span class="fl-dot fl-dot--online" aria-hidden="true"></span>'
                   f'<span style="flex:1">Production</span>{I("chevrons-up-down", 14, style="color:var(--faint)")}</div>'
                   f'<div class="fl-envcard__meta">298 online · 5 waiting · 9 offline</div>'
                   f'<div class="fl-envcard__strip" aria-hidden="true">{strip}</div></div>')
    return (f'<div class="fl-side__foot">'
            f'<button type="button" class="fl-nav__row">{I("sparkle", 15)}<span>Ask Floor</span>{keys("⌘", "J")}</button>'
            f'<a class="fl-nav__row" href="#">{I("book-open", 15)}<span>Docs</span>{I("arrow-up-right", 14, style="color:var(--faint)")}</a>'
            f'{envcard}'
            f'<button type="button" class="fl-account"><span class="fl-avatar">{av}</span><span class="fl-account__name">{who}</span>'
            f'<span class="fl-account__meta">{role}</span></button></div>')


def sidebar(t, open_group, current):
    return (f'<aside class="fl-side r10-side" aria-label="Street Lights">{side_top()}{search(t)}'
            f'{nav_tree(t, open_group, current)}{side_foot()}</aside>')


def team_sidebar(t, current='Projects', team=None, me=None):
    name = (team or ('', '', 'Yarrel', ''))[2]
    rows = ''.join(
        f'<a class="fl-nav__row" href="{t.link(b) if b else "#"}"{" aria-current=\"page\"" if lbl == current else ""}>{I(ic, 15)}<span>{lbl}</span></a>'
        for lbl, ic, b in [('Projects', 'house', None), ('Usage', 'chart-column', 'R10-TeamUsage'), ('Billing', 'credit-card', 'R10-TeamBilling'),
                           ('Team', 'users', None), ('AI tools', 'sparkles', 'R10-AiTools')])
    return (f'<aside class="fl-side r10-side" aria-label="{name}">{side_top(team)}{search(t)}'
            f'<nav class="fl-nav" aria-label="{name}">{rows}</nav>{side_foot(env=False, me=me)}</aside>')


# ---------------------------------------------------------------- pane header and phone bar
def project_pill():
    return (f'<button type="button" class="fl-project-pill"><span class="fl-project-dot" style="background:var(--project-orange)" aria-hidden="true">SL</span>'
            f'Street Lights{I("chevrons-up-down", 14)}</button>')


def crumbs(*parts):
    out = []
    for i, p in enumerate(parts):
        if i:
            out.append(I('chevron-right', 14))
        if i == len(parts) - 1:
            out.append(f'<span aria-current="page">{p}</span>')
        else:
            out.append(f'<a href="#">{p}</a>')
    return '<nav class="fl-crumbs" aria-label="Breadcrumb">' + ''.join(out) + '</nav>'


def panehead(*parts, pill=True, end=None):
    left = (project_pill() + '<span class="r10-slash" aria-hidden="true">/</span>') if pill else ''
    end = end if end is not None else f'<button type="button" class="fl-ask">{I("sparkle", 14)}Ask Floor</button>'
    return f'<header class="fl-panehead">{left}{crumbs(*parts)}<div class="r10-panehead__end">{end}</div></header>'


def mobilebar(title, sub, left='menu', right='sparkle', right_label='Ask Floor', band=True):
    left_btn = f'<button type="button" class="fl-roundbtn" aria-label="{"Menu" if left == "menu" else "Back"}">{I(left, 18)}</button>'
    band_html = '<span class="fl-band-avatar" style="background:var(--project-orange)" aria-hidden="true">SL</span>' if band else ''
    right_btn = f'<button type="button" class="fl-roundbtn" aria-label="{right_label}">{I(right, 18)}</button>' if right else ''
    return (f'<header class="fl-mobilebar r10-mobilebar">{left_btn}{band_html}<div class="fl-mobilebar__title"><strong>{title}</strong>'
            f'<span>{sub}</span></div>{right_btn}</header>')


def shell(t, side, pane_inner, extra='', mobile=None, list_pane=''):
    mb = mobile or mobilebar('Street Lights', 'Home')
    return (f'<div class="fl r10" data-theme="{t.name}">{mb}{side}{list_pane}'
            f'<main class="fl-pane r10-pane">{pane_inner}</main>{extra}</div>')


# ---------------------------------------------------------------- charts
def smooth(pts):
    """A Catmull-Rom curve through the points, as SVG cubic segments."""
    d = f'M{pts[0][0]:.1f},{pts[0][1]:.1f}'
    for i in range(len(pts) - 1):
        p0 = pts[i - 1] if i else pts[i]
        p1, p2 = pts[i], pts[i + 1]
        p3 = pts[i + 2] if i + 2 < len(pts) else p2
        c1 = (p1[0] + (p2[0] - p0[0]) / 6, p1[1] + (p2[1] - p0[1]) / 6)
        c2 = (p2[0] - (p3[0] - p1[0]) / 6, p2[1] - (p3[1] - p1[1]) / 6)
        d += f' C{c1[0]:.1f},{c1[1]:.1f} {c2[0]:.1f},{c2[1]:.1f} {p2[0]:.1f},{p2[1]:.1f}'
    return d


# Devices online, every 30 minutes over the last 24 hours (14:30 yesterday to 14:30 today).
ONLINE = [300, 301, 300, 299, 301, 302, 301, 300, 300, 301, 299, 300, 298, 297, 299, 300, 300, 299,  # to 23:30
          298, 296, 291, 284, 281, 283, 289, 295, 298, 300, 301, 300, 301, 302, 301, 300, 299, 300,  # to 08:30
          301, 300, 299, 300, 301, 299, 296, 297, 298, 299, 298, 298, 298]


def area_chart(gid, values, lo, hi, ticks, limit=None, limit_label='', xlabels=(), cursor=None, h=168):
    n = len(values)
    W, H = 1000.0, 200.0
    pts = [(i * W / (n - 1), H - (v - lo) / (hi - lo) * H) for i, v in enumerate(values)]
    line = smooth(pts)
    area = line + f' L{W:.1f},{H:.1f} L0,{H:.1f} Z'
    pct = lambda v: (hi - v) / (hi - lo) * 100  # noqa: E731
    grid = ''.join(f'<span class="r10-chart__grid" style="top:{pct(v):.2f}%"></span>' for v in ticks)
    ylab = ''.join(f'<span style="top:{pct(v):.2f}%">{v}</span>' for v in ticks)
    lim = (f'<span class="r10-chart__limit" style="top:{pct(limit):.2f}%"><span>{limit_label}</span></span>') if limit else ''
    xl = ''.join(f'<span style="left:{x}%">{lbl}</span>' for x, lbl in xlabels)
    cur = ''
    if cursor is not None:
        i, tip_time, tip_val = cursor
        x = i / (n - 1) * 100
        y = pct(values[i])
        side = 'right' if x > 60 else 'left'
        pos = f'right:{100 - x + 1.5:.2f}%' if side == 'right' else f'left:{x + 1.5:.2f}%'
        cur = (f'<span class="r10-chart__cursor" style="left:{x:.2f}%"></span><span class="r10-chart__dot" style="left:{x:.2f}%;top:{y:.2f}%"></span>'
               f'<span class="r10-chart__tip" style="{pos};top:{max(y - 30, 0):.2f}%"><span>{tip_time}</span><b>{tip_val}</b></span>')
    svg = (f'<svg viewBox="0 0 {W:.0f} {H:.0f}" preserveAspectRatio="none" aria-hidden="true">'
           f'<defs><linearGradient id="{gid}" x1="0" y1="0" x2="0" y2="1"><stop offset="0" style="stop-color:var(--brand);stop-opacity:0.26"/>'
           f'<stop offset="1" style="stop-color:var(--brand);stop-opacity:0"/></linearGradient></defs>'
           f'<path d="{area}" fill="url(#{gid})"/>'
           f'<path d="{line}" fill="none" style="stroke:var(--brand)" stroke-width="2" stroke-linejoin="round" vector-effect="non-scaling-stroke"/></svg>')
    return (f'<div class="r10-chart" style="--h:{h}px"><div class="r10-chart__y" aria-hidden="true">{ylab}</div>'
            f'<div class="r10-chart__plot">{grid}{lim}{svg}{cur}</div><div class="r10-chart__x" aria-hidden="true">{xl}</div></div>')


def spark(values, color='var(--brand)', w=120, h=28):
    lo, hi = min(values), max(values)
    pts = [(i * w / (len(values) - 1), h - 2 - (v - lo) / ((hi - lo) or 1) * (h - 4)) for i, v in enumerate(values)]
    return (f'<svg class="r10-spark" viewBox="0 0 {w} {h}" preserveAspectRatio="none" aria-hidden="true">'
            f'<path d="{smooth(pts)}" fill="none" style="stroke:{color}" stroke-width="1.5" vector-effect="non-scaling-stroke"/></svg>')


# ---------------------------------------------------------------- shared page parts
def strip(cells, n=None):
    out = []
    for label, value, unit, foot, tone, href in cells:
        tag = 'a' if href else 'div'
        h = f' href="{href}"' if href else ''
        out.append(f'<{tag} class="r10-strip__cell"{h}><span class="r10-strip__label">{label}</span>'
                   f'<span class="r10-strip__value"><b>{value}</b>{f"<span>{unit}</span>" if unit else ""}</span>'
                   f'<span class="r10-strip__foot{f" is-{tone}" if tone else ""}">{foot}</span></{tag}>')
    style = f' style="--n:{n}"' if n else ''
    return f'<div class="r10-strip"{style}>' + ''.join(out) + '</div>'


def props(rows):
    return '<dl class="r10-props">' + ''.join(f'<div class="r10-prop"><dt>{k}</dt><dd>{v}</dd></div>' for k, v in rows) + '</dl>'


def rail_section(title, body, end='', hid=None):
    hid = hid or 'r-' + title.lower().replace(' ', '-')
    return (f'<section class="r10-railsec" aria-labelledby="{hid}"><div class="r10-railhead"><h2 id="{hid}" class="r10-railtitle">{title}</h2>{end}</div>{body}</section>')


def need(icon_name, tone, title, sub, action, href='#'):
    return (f'<div class="r10-need">{chip_icon(icon_name, tone)}<div class="r10-need__text"><span class="r10-need__title">{title}</span>'
            f'<span class="r10-need__sub">{sub}</span></div>{btn(action, "secondary", "sm", href=href)}</div>')


def tile(id_, state, sub):
    return f'<a class="r10-tile r10-tile--{state}" href="#"><b>{id_}</b><span>{sub}</span></a>'


def feed(rows):
    tone = {'good': 'var(--success)', 'bad': 'var(--destructive)', 'wait': 'var(--warning)', 'off': 'var(--faint)',
            'project': 'var(--project-orange)', 'info': 'var(--info)'}
    out = []
    for tn, text, sub, when, href in rows:
        out.append(f'<li><a href="{href}"><span class="fl-dot" style="background:{tone[tn]}" aria-hidden="true"></span>'
                   f'<span class="r10-feed__text">{text}</span>{f"<span class=r10-feed__sub>{sub}</span>" if sub else "<span class=r10-feed__sub></span>"}'
                   f'<span class="r10-feed__when">{when}</span></a></li>')
    return '<ul class="r10-feed">' + ''.join(out) + '</ul>'


def segmented(label, opts, on):
    return (f'<div class="fl-segmented" role="radiogroup" aria-label="{label}">' +
            ''.join(f'<button type="button" class="fl-segment" role="radio" aria-checked="{"true" if o == on else "false"}">{o}</button>' for o in opts) + '</div>')


# ================================================================= 10A Home
def home_main(t, phone=False):
    needs = ''.join([
        need('user-plus', 'warning', '5 devices are waiting to join', 'Check the code each one shows before you let it in.', 'Review', t.link('R10-Devices')),
        need('battery-low', 'danger', 'Battery low on 4 lights in Clifton', 'Rule: battery under 20% · since 14:01', 'Look'),
        need('wifi-off', '', 'SL-GW-0117 is offline', 'Last seen 3 h ago in Clifton. Its lights keep their schedule.', 'Look'),
        need('rocket', 'danger', 'The last deploy of alerts failed', 'c81d2e4 · cargo test: 2 tests failed', 'See why', t.link('R10-Deploys')),
    ])
    needs_card = (f'<section class="fl-card" aria-labelledby="h-needs"><div class="fl-card__header"><h2 class="fl-card__title" id="h-needs">Needs you'
                  f'<span class="r10-count">4</span></h2><a class="r10-link type-caption" href="#">Alerts</a></div>{needs}</section>')
    stats = strip([
        ('Devices online', '298', 'of 312', '5 waiting to join', 'warning', t.link('R10-Devices')),
        ('Cameras', '4', 'live', '2 being watched now', '', '#'),
        ('Messages', '412', 'sent today', 'Email, SMS, WhatsApp', '', '#'),
        ('Deploys', '46', 'deploys', 'Last 2 h ago', '', t.link('R10-Deploys')),
    ])
    xl = [(0, '14:30'), (25, '20:30'), (50, '02:30'), (75, '08:30'), (100, 'Now')]
    chart = (f'<section class="fl-card r10-chartcard" aria-labelledby="h-online"><div class="fl-card__header">'
             f'<div><h2 class="fl-card__title" id="h-online">Devices online</h2><p class="fl-card__desc">Last 24 hours, every 30 minutes</p></div>'
             f'{segmented("Range", ["24 h", "7 d", "30 d"], "24 h")}</div>'
             f'<div class="fl-card__body"><div class="r10-chartnums"><span class="r10-chartnums__big"><b>298</b><span>online now</span></span>'
             f'<span class="r10-chartnums__note">Lowest 281 at 03:00, during a power cut in Clifton</span></div>'
             f'{area_chart("g-home", ONLINE, 270, 315, [280, 290, 300, 310], limit=307, limit_label="307 joined", xlabels=xl, cursor=(38, "09:30 today", "300 online"), h=150 if phone else 168)}'
             f'</div></section>')
    tiles = ''.join([
        tile('SL-LT-3302', 'waiting', 'Waiting to join'), tile('SL-LT-3303', 'waiting', 'Waiting to join'),
        tile('SL-LT-3304', 'waiting', 'Waiting to join'), tile('SL-GW-0117', 'offline', 'Offline'),
        tile('SL-LT-1873', 'offline', 'Offline'), tile('SL-LT-1880', 'offline', 'Offline'),
        tile('SL-GW-0141', 'online', 'v2.4.1'), tile('SL-LT-2207', 'online', 'v2.4.1'), tile('SL-LT-2208', 'online', 'v2.4.1'),
        tile('SL-LT-2210', 'online', 'v2.4.0'), tile('SL-LT-2211', 'online', 'v2.4.0'),
    ]) + '<a class="r10-tile r10-tile--more" href="#">301 more</a>'
    if phone:
        tiles = ''.join([tile('SL-LT-3302', 'waiting', 'Waiting to join'), tile('SL-GW-0117', 'offline', 'Offline'),
                         tile('SL-GW-0141', 'online', 'v2.4.1')]) + '<a class="r10-tile r10-tile--more" href="#">309 more</a>'
    fleet = (f'<section aria-labelledby="h-fleet"><div class="r10-sechead"><h2 class="type-heading" id="h-fleet">Fleet</h2>'
             f'<span class="r10-sechead__meta">298 of 312 online</span>'
             f'<span class="r10-sechead__end"><span class="r10-legend"><span class="fl-dot fl-dot--sm fl-dot--online" aria-hidden="true"></span>Online 298</span>'
             f'<span class="r10-legend"><span class="r10-ring" aria-hidden="true"></span>Waiting 5</span>'
             f'<span class="r10-legend"><span class="fl-dot fl-dot--sm" aria-hidden="true"></span>Offline 9</span></span></div>'
             f'<div class="r10-tiles">{tiles}</div></section>')
    rows = [
        ('good', 'SL-LT-2210 updated to 2.4.1', 'wave 2 of 3', '4m', '#'),
        ('wait', 'A new device asked to join: SL-LT-3304', 'code K7Q-4MX', '18m', t.link('R10-Devices')),
        ('bad', 'Battery low on 4 lights in Clifton', 'rule battery-low', '31m', '#'),
        ('project', 'api deployed to production', '4e1c9a2 · Report battery in percent', '2h', t.link('R10-Deploys')),
        ('off', 'SL-GW-0117 went offline', 'last message 11:24', '3h', '#'),
        ('good', 'Wave 1 of v2.4.1 finished', '100 lights · 0 failed', '6h', '#'),
        ('good', '412 messages sent today', 'email, SMS, WhatsApp', '6h', '#'),
        ('bad', 'Deploy of alerts failed', 'c81d2e4 · Retry failed sends', '1d', t.link('R10-Deploys')),
    ]
    if phone:
        rows = rows[:5]
    activity = (f'<section aria-labelledby="h-act"><div class="r10-sechead" style="margin-bottom:var(--space-1)"><h2 class="type-heading" id="h-act">Recent activity</h2>'
                f'<span class="r10-sechead__end"><a class="r10-link" href="#">Logs</a></span></div>{feed(rows)}</section>')
    return needs_card, stats, chart, fleet, activity


def home_rail(t):
    status = '<span class="fl-dot fl-dot--sm fl-dot--waiting" aria-hidden="true"></span>Waiting on you'
    p = props([
        ('Status', status), ('Environment', 'Production'), ('Short name', '<span class="fl-mono">sl</span>'),
        ('Address', '<a class="r10-link--brand" href="#">lights.yarrel.com</a>'),
        ('Repository', brand_cell('github', 'yarrel/street-lights')), ('Created', '12 Oct 2026'),
    ])
    roll = (f'<div class="fl-card"><div class="fl-card__body" style="display:flex;flex-direction:column;gap:var(--space-2)">'
            f'<div style="display:flex;align-items:baseline;justify-content:space-between;gap:8px"><span class="type-heading"><span class="fl-mono">v2.4.1</span> to street lights</span>'
            f'<span class="fl-num fl-muted type-caption">64%</span></div>'
            f'<div class="fl-progress" role="progressbar" aria-label="v2.4.1 rollout" aria-valuenow="64" aria-valuemin="0" aria-valuemax="100"><span style="width:64%"></span></div>'
            f'<span class="type-caption fl-muted">200 of 312 updated · 0 failed · next wave at 15:30</span></div>'
            f'<div class="fl-card__footer"><span>Stops by itself above 2% errors</span>{btn("Pause", "secondary", "sm", ic="circle-pause")}</div></div>')
    meters = ''.join(
        f'<div class="r10-meter"><div class="r10-meter__row"><span>{k}</span><span>{v}</span></div>'
        f'<div class="fl-progress{" fl-progress--warning" if pc >= 80 else ""}" aria-hidden="true"><span style="width:{pc}%"></span></div></div>'
        for k, v, pc in [('Messages', '12,480 of 50,000', 25), ('Files', '4.2 of 20 GB', 21), ('Database', '8.6 of 10 GB', 86)])
    usage = f'{meters}<a class="r10-link type-caption" href="#" style="margin-top:var(--space-1)">Usage and plan</a>'
    return (rail_section('Properties', p) +
            rail_section('Rolling out', roll, '<a class="r10-link type-caption" href="#">Releases</a>') +
            rail_section('This month', usage, '<span class="type-caption fl-faint">Pro plan</span>'))


def home_head():
    return ('<header class="r10-head"><span class="r10-ptile" style="--c:var(--project-orange)" aria-hidden="true">SL</span>'
            '<div class="r10-head__text"><h1 class="type-title-1 r10-head__title">Street Lights</h1>'
            '<p class="r10-head__desc">312 devices and 4 cameras in Lahore and Karachi.</p></div>'
            f'<div class="r10-head__actions">{btn("Open map", "secondary", ic="map")}{btn("Add devices", "primary", ic="plus")}</div></header>')


def home_page(t):
    needs_card, stats, chart, fleet, activity = home_main(t)
    page = (f'<div class="r10-page"><div class="r10-cols"><div class="r10-main">{home_head()}{needs_card}{stats}{chart}{fleet}{activity}</div>'
            f'<aside class="r10-rail" aria-label="About this project">{home_rail(t)}</aside></div></div>')
    return panehead('Home') + page


def board_home(t, overlay=''):
    return shell(t, sidebar(t, None, 'Home'), home_page(t), extra=overlay)


# ================================================================= 10B Devices (split: list pane and device)
WAITING = [('SL-LT-3302', 'A1F3 9C0E'), ('SL-LT-3303', '7B22 E4D1'), ('SL-LT-3304', 'C09A 11F8'), ('SL-LT-3305', '5E6D 0B37'), ('SL-LT-3306', '92C4 7A5E')]
OFFLINE = [('SL-GW-0117', 'Clifton, Karachi', '2.4.0', '3h'), ('SL-LT-1873', 'Clifton, Karachi', '2.4.0', '3h'), ('SL-LT-1880', 'Clifton, Karachi', '2.4.0', '3h'),
           ('SL-LT-1902', 'Clifton, Karachi', '2.4.0', '3h'), ('SL-LT-0418', 'Model Town', '2.3.2', '2d')]
ONLINE_ROWS = [('SL-GW-0098', 'Mall Road', '2.4.1', '4s'), ('SL-GW-0102', 'Mall Road', '2.4.1', '6s'), ('SL-GW-0141', 'Gulberg III', '2.4.1', '2s'),
               ('SL-LT-2207', 'Mall Road', '2.4.1', '12s'), ('SL-LT-2208', 'Mall Road', '2.4.1', '9s'), ('SL-LT-2210', 'Mall Road', '2.4.1', '4s'),
               ('SL-LT-2211', 'Mall Road', '2.4.0', '21s'), ('SL-LT-2212', 'Mall Road', '2.4.0', '18s'), ('SL-LT-2230', 'Gulberg III', '2.4.0', '7s'),
               ('SL-LT-2231', 'Gulberg III', '2.4.0', '15s'), ('SL-LT-2232', 'Gulberg III', '2.4.0', '11s')]


def state_icon(s):
    return f'<span class="r10-state r10-state--{s}" aria-hidden="true"><span></span></span>'


def list_rows(selected='SL-GW-0141', limit_online=None, t=None):
    out = []
    out.append(f'<div class="r10-group">{I("chevron-down", 12)}{state_icon("waiting")}Waiting to join<span class="r10-n">5</span>'
               f'<a class="r10-review" href="#">Review 5</a></div>')
    for hid, fp in WAITING:
        out.append(f'<a class="r10-row" href="#">{state_icon("waiting")}<span class="r10-row__id">{hid}</span>'
                   f'<span class="r10-row__site">Fingerprint <span class="fl-mono">{fp}</span></span><span class="r10-row__when">18m</span></a>')
    out.append(f'<div class="r10-group">{I("chevron-down", 12)}{state_icon("offline")}Offline<span class="r10-n">9</span></div>')
    for hid, site, fw, when in OFFLINE:
        out.append(f'<a class="r10-row" href="#">{state_icon("offline")}<span class="r10-row__id">{hid}</span>'
                   f'<span class="r10-row__site">{site}</span><span class="r10-row__fw">{fw}</span><span class="r10-row__when">{when}</span></a>')
    out.append(f'<a class="r10-row" href="#" style="color:var(--muted-foreground);gap:var(--space-2)"><span style="width:12px"></span>4 more offline</a>')
    out.append(f'<div class="r10-group">{I("chevron-down", 12)}{state_icon("online")}Online<span class="r10-n">298</span></div>')
    rows = ONLINE_ROWS if limit_online is None else ONLINE_ROWS[:limit_online]
    for hid, site, fw, when in rows:
        cur = ' aria-current="page"' if hid == selected else ''
        href = t.link('R10-Device') if t else '#'
        out.append(f'<a class="r10-row" href="{href}"{cur}>{state_icon("online")}<span class="r10-row__id">{hid}</span>'
                   f'<span class="r10-row__site">{site}</span><span class="r10-row__fw">{fw}</span><span class="r10-row__when">{when}</span></a>')
    return ''.join(out)


def filters(on='All'):
    return ('<div class="r10-filters" role="radiogroup" aria-label="Show">' +
            ''.join(f'<button type="button" class="r10-pill" role="radio" aria-checked="{"true" if k == on else "false"}">{k} <span>{n}</span></button>'
                    for k, n in [('All', 312), ('Online', 298), ('Waiting', 5), ('Offline', 9)]) + '</div>')


def device_head(t, compact=False, actions=None):
    title_cls = 'type-title-2' if compact else 'type-title-1'
    chips = ('<dl class="r10-chips">' + ''.join(
        f'<div><dt>{k}</dt><dd><i style="--c:{c}"></i>{v}</dd></div>'
        for k, v, c in [('Type', 'sl-gateway', 'var(--info)'), ('Firmware', '2.4.1', 'var(--violet)'), ('Last seen', 'Now', 'var(--success)'), ('Joined', '12 Oct 2026', 'var(--faint)')]) + '</dl>')
    acts = actions if actions is not None else (
        f'{btn(None, "ghost", "icon", ic="ellipsis", aria="More actions")}{btn("Send command", "secondary", ic="send")}'
        f'{btn("Connect", "primary", ic="terminal", href=t.link("R10-Connect"))}')
    head = (f'<header class="r10-head" style="align-items:flex-start"><div class="r10-head__text">'
            f'<h1 class="{title_cls} r10-head__title">SL-GW-0141 {badge("Online", "success", dot="online")}</h1>'
            f'<p class="r10-head__desc">Gateway · Gulberg III, Lahore <span class="fl-mono fl-faint type-mono-small" style="margin-left:6px">sl/SL-GW-0141/#</span></p>'
            f'</div><div class="r10-head__actions">{acts}</div></header>')
    return head if compact else f'<div class="r10-devhead">{head}{chips}</div>'


def health_strip():
    return strip([
        ('Signal', '−61', 'dBm', 'Good', 'success', None),
        ('Uptime', '6 h 12 m', '', 'Since 08:20 today', '', None),
        ('Free memory', '182', 'MB', 'of 512 MB', '', None),
        ('Board temp', '41', '°C', 'Normal', '', None),
        ('CPU', '12', '%', 'Average, last hour', '', None),
    ], n=5)


def conn_bar():
    segs = []
    for i in range(48):
        cls = ' class="is-off"' if i in (24, 25) else (' class="is-weak"' if i in (23, 26) else '')
        segs.append(f'<span{cls}></span>')
    return (f'<section class="fl-card" aria-labelledby="h-conn"><div class="fl-card__header"><div><h2 class="fl-card__title" id="h-conn">Connection, last 24 h</h2>'
            f'<p class="fl-card__desc">Connected 23 h 2 m · dropped once, from 02:30 to 03:28</p></div>{badge("99.4%", "success")}</div>'
            f'<div class="fl-card__body"><div class="r10-conn" role="img" aria-label="Connected all day except 02:30 to 03:28">{"".join(segs)}</div>'
            f'<div class="r10-conn__axis" aria-hidden="true"><span>14:30</span><span>20:30</span><span>02:30</span><span>08:30</span><span>Now</span></div></div></section>')


def telemetry_card():
    rows = [('Lamps on', '46 <span class="fl-faint">of 48</span>', [44, 45, 46, 46, 46, 47, 46, 46, 46]),
            ('Mains', '229 <span class="fl-faint">V</span>', [231, 230, 228, 229, 226, 229, 230, 229, 229]),
            ('Ambient light', '3 <span class="fl-faint">lux</span>', [40, 22, 9, 4, 3, 3, 2, 3, 3]),
            ('Cabinet door', 'Closed', None)]
    body = ''.join(
        f'<div class="r10-setrow" style="min-height:48px;padding:var(--space-2) var(--space-4)"><div class="r10-setrow__text"><span>{k}</span><b class="fl-num">{v}</b></div>'
        f'<div style="width:96px;flex-shrink:0">{spark(s) if s else ""}</div></div>' for k, v, s in rows)
    return (f'<section class="fl-card" aria-labelledby="h-tel"><div class="fl-card__header"><h2 class="fl-card__title" id="h-tel">Telemetry</h2>'
            f'<a class="r10-link type-caption" href="#">All readings</a></div>{body}</section>')


def events_card():
    ev = [('var(--success)', 'Rebooted after updating to 2.4.1', 'Today 08:20 · wave 1'), ('var(--info)', 'Downloaded 2.4.1', 'Today 08:18 · 14.2 MB'),
          ('var(--warning)', 'Cabinet door opened, closed 9 min later', 'Yesterday 19:42'), ('var(--faint)', 'Ali set it to report every 30 s', '11 Dec')]
    items = ''.join(f'<li><i style="--c:{c}"></i><div class="r10-events__text"><b>{a}</b><span>{b}</span></div></li>' for c, a, b in ev)
    return (f'<section class="fl-card" aria-labelledby="h-ev"><div class="fl-card__header"><h2 class="fl-card__title" id="h-ev">Recent events</h2>'
            f'<a class="r10-link type-caption" href="#">Logs</a></div><div class="fl-card__body"><ul class="r10-events">{items}</ul></div></section>')


def identity_card():
    kv = [('Device ID', '<span class="fl-mono">dev_01J8ZK4M7Q2V</span>'), ('Key fingerprint', '<span class="fl-mono">SHA256:3f9a 1c0e 77b2 e4d1</span> (P-256)'),
          ('Token', 'Renews hourly · last 14:02 · 1,284 issued'), ('Allowed topics', '<span class="fl-mono">sl/SL-GW-0141/#</span>')]
    body = '<dl class="r10-kv">' + ''.join(f'<dt>{k}</dt><dd>{v}</dd>' for k, v in kv) + '</dl>'
    return (f'<section class="fl-card" aria-labelledby="h-id"><div class="fl-card__header"><h2 class="fl-card__title" id="h-id">Identity</h2>'
            f'{btn("Revoke", "danger-outline", "sm")}</div><div class="fl-card__body">{body}</div></section>')


def device_page(t):
    health = (f'<section aria-labelledby="h-health"><div class="r10-sechead"><h2 class="type-heading" id="h-health">Health</h2>'
              f'<span class="r10-sechead__end">Reported 2 s ago</span></div>{health_strip()}</section>')
    return (f'<div class="r10-page"><div class="r10-stack">{device_head(t)}{health}{conn_bar()}'
            f'<div class="r10-grid2">{telemetry_card()}{events_card()}</div>{identity_card()}</div></div>')


# ================================================================= 10C Connect (terminal)
TERM = '''<span class="t-dim">Connected to sl-gw-0141 through Floor. Recording for the audit log.</span>
<span class="t-green">pi@sl-gw-0141</span>:<span class="t-blue">~</span>$ systemctl status floor-agent
<span class="t-green">●</span> floor-agent.service - Floor device agent
     Loaded: loaded (/etc/systemd/system/floor-agent.service; enabled)
     Active: <span class="t-green">active (running)</span> since Mon 2026-12-14 08:20:41 PKT; 6h ago
   Main PID: 812 (floor-agent)
     Memory: 18.4M
<span class="t-green">pi@sl-gw-0141</span>:<span class="t-blue">~</span>$ journalctl -u floor-agent -n 6 --no-pager
Dec 14 14:31:58 sl-gw-0141 floor-agent[812]: <span class="t-dim">telemetry</span> lamps_on=46 mains_v=229 lux=3
Dec 14 14:32:28 sl-gw-0141 floor-agent[812]: <span class="t-dim">telemetry</span> lamps_on=46 mains_v=229 lux=3
Dec 14 14:32:41 sl-gw-0141 floor-agent[812]: <span class="t-amber">warn</span> SL-LT-2231 did not answer, retry 1 of 3
Dec 14 14:32:43 sl-gw-0141 floor-agent[812]: SL-LT-2231 answered after retry
Dec 14 14:32:58 sl-gw-0141 floor-agent[812]: <span class="t-dim">telemetry</span> lamps_on=46 mains_v=229 lux=3
Dec 14 14:33:12 sl-gw-0141 floor-agent[812]: <span class="t-dim">command</span> dim zone=gulberg-3 level=70 <span class="t-green">ok</span>
<span class="t-green">pi@sl-gw-0141</span>:<span class="t-blue">~</span>$ <span class="t-cursor"></span>'''


def terminal(h=640, phone=False):
    bar = (f'<div class="fl-terminal__bar"><span class="r10-live-dot" aria-hidden="true"></span><strong>pi@sl-gw-0141</strong>'
           f'<span class="t-dim fl-num" style="color:#7a7f87">00:12:31</span><span class="fl-rec">Recording</span>'
           f'<div class="r10-term__tools"><button type="button" class="r10-iconbtn" aria-label="Copy selection">{I("copy", 14)}</button>'
           f'<button type="button" class="r10-iconbtn" aria-label="Full screen">{I("maximize-2", 14)}</button></div></div>') if not phone else ''
    foot = (f'<div class="r10-term__foot"><span>{I("lock", 13)}Through Floor, no open ports on the device</span>'
            f'<span>{I("history", 13)}Kept in the audit log for 30 days</span><span style="margin-left:auto">{keys("Ctrl", "D")} ends the session</span></div>') if not phone else ''
    return (f'<section class="fl-terminal r10-term" style="--h:{h}px" aria-label="Terminal on SL-GW-0141">{bar}'
            f'<div class="fl-terminal__screen" role="log">{TERM}</div>{foot}</section>')


def connect_rail(t):
    sess = props([('Who', '<span class="fl-avatar fl-avatar--sm">A</span>Ali'), ('Started', '14:20 today'),
                  ('Device', '<span class="fl-mono">SL-GW-0141</span>'), ('Shell', 'bash, as pi')])
    cli = ('<p class="type-caption fl-muted" style="margin-bottom:var(--space-2)">Open the same kind of session from your own terminal:</p>'
           '<pre class="fl-code r10-cmd">floor connect sl/SL-GW-0141'
           f'<button type="button" class="fl-code__copy" aria-label="Copy command">{I("copy", 14)}</button></pre>'
           '<p class="type-caption fl-muted" style="margin-top:var(--space-2)">AI agents use it through Floor MCP, and you approve each session.</p>')
    past = ''.join(
        f'<div class="r10-session"><span class="fl-avatar fl-avatar--sm">{a}</span><div class="r10-session__text"><b>{who}</b><span>{when}</span></div>'
        f'{btn("Replay", "ghost", "sm", ic="circle-play")}</div>'
        for a, who, when in [('A', 'Ali', '2 days ago · 8 min'), ('SK', 'Sara Khan', '9 Dec · 22 min'), ('A', 'Ali', '2 Dec · 3 min')])
    return (rail_section('This session', sess) + rail_section('From your terminal', cli) +
            rail_section('Earlier sessions', f'<div>{past}</div>', '<a class="r10-link type-caption" href="#">Audit log</a>'))


def board_connect(t):
    acts = f'{btn("Send command", "secondary", ic="send")}{btn("End session", "danger-outline", ic="circle-stop")}'
    page = (f'<div class="r10-page"><div class="r10-cols"><div class="r10-main" style="gap:var(--space-5)">{device_head(t, compact=True, actions=acts)}'
            f'{terminal()}</div><aside class="r10-rail" aria-label="Session">{connect_rail(t)}</aside></div></div>')
    mb = mobilebar('SL-GW-0141', 'Terminal', left='arrow-left', right='circle-stop', right_label='End session')
    return shell(t, sidebar(t, 'fleet', 'Devices'), panehead('Fleet', 'Devices', 'SL-GW-0141', 'Terminal') + page, mobile=mb)


# ================================================================= 10D Deploys
def live_card(name, kind, meta, where, failed=False):
    b = badge('Last deploy failed', 'warning') if failed else badge('Live', 'success', dot='online')
    return (f'<div class="r10-live{" is-failed" if failed else ""}"><div class="r10-live__top"><span class="r10-live__name">{I("box", 14, style="color:var(--muted-foreground)")}{name}</span>{b}</div>'
            f'<span class="r10-live__meta">{kind} · {meta}</span><span class="r10-live__where">{where}</span></div>')


DEPLOYS = [
    # target, kind, env, sha, message, who, status, note (address, error or progress), when, selected
    ('api', 'Backend', 'Production', '5d3a8f0', 'Dim lights 20 minutes before sunrise', 'A', 'building', 'Building for 48 s', 'now', True),
    ('api', 'Backend', 'Production', '4e1c9a2', 'Report battery in percent', 'A', 'live', 'lights.yarrel.com/api', '2h', False),
    ('dashboard', 'Site', 'Preview #42', '3b9e21c', 'New map legend', 'SK', 'ready', 'dashboard-sl-pr-42.preview.usefloor.dev', '3h', False),
    ('alerts', 'App', 'Production', 'c81d2e4', 'Retry failed sends', 'SK', 'failed', 'cargo test: 2 tests failed', '1d', False),
    ('dashboard', 'Site', 'Production', '91b07d3', 'Fix the footer on phones', 'SK', 'live', 'lights.yarrel.com', '1d', False),
    ('api', 'Backend', 'Production', '2f7c0e9', 'Faster device list', 'A', 'replaced', 'Replaced by 4e1c9a2', '12 Dec', False),
    ('alerts', 'App', 'Production', '7a2f310', 'Send SMS through the fallback', 'A', 'live', 'lights.yarrel.com/hooks', '11 Dec', False),
    ('api', 'Backend', 'Preview #39', 'e5a1b77', 'Try MQTT batching', 'A', 'removed', 'Pull request closed', '10 Dec', False),
]

STATUS = {'building': ('Building', 'info'), 'live': ('Live', 'success'), 'ready': ('Ready', 'brand'), 'failed': ('Failed', 'danger'),
          'replaced': ('Replaced', 'neutral'), 'removed': ('Removed', 'neutral')}


def spinner_badge(label='Building'):
    return (f'<span class="fl-badge fl-badge--info"><span class="fl-spinner" style="width:10px;height:10px;border-width:1.5px;'
            f'border-color:color-mix(in oklab,var(--info) 30%,transparent);border-top-color:var(--info)" aria-hidden="true"></span>{label}</span>')


DEPLOY_LOG = '''<span class="t-dim">14:31:02</span>  Cloning yarrel/street-lights
<span class="t-dim">14:31:04</span>  Restored the build cache <span class="t-dim">(412 MB)</span>
<span class="t-dim">14:31:05</span>  <span class="t-ink">cargo build --release --locked</span>
<span class="t-dim">14:31:19</span>     Compiling floor v0.18.2
<span class="t-dim">14:31:33</span>     Compiling sunrise v0.4.0
<span class="t-dim">14:31:41</span>     Compiling sl-api v1.12.0 (/src)
<span class="t-dim">14:31:50</span>  <span class="t-cursor"></span>'''


# ================================================================= Shared page pieces (every page: sidebar + one page pane)
def page_head(title, desc, actions='', mono=False, after_title=''):
    t_cls = 'type-title-1 r10-head__title' + (' fl-mono' if mono else '')
    return (f'<header class="r10-head"><div class="r10-head__text"><h1 class="{t_cls}">{title}{after_title}</h1>'
            f'<p class="r10-head__desc">{desc}</p></div><div class="r10-head__actions">{actions}</div></header>')


def select(label, value, w=None):
    st = f' style="width:{w}"' if w else ''
    return (f'<button type="button" class="fl-select r10-fselect"{st} aria-label="{label}"><span class="fl-select__value">{value}</span>'
            f'{I("chevron-down")}</button>')


def search_box(ph, w=None):
    st = f' style="flex-basis:{w}"' if w else ''
    return (f'<label class="r10-search"{st}>{I("search", 14)}<span class="fl-sr">{ph}</span>'
            f'<input class="fl-input" type="search" placeholder="{ph}"></label>')


def toolbar(*parts, end=''):
    return f'<div class="r10-toolbar">{"".join(parts)}<span class="r10-grow"></span>{end}</div>'


def table(heads, rows, sel=None):
    """heads: (label, width, cls); rows: lists of cell html; sel: index of the selected row."""
    th = ''.join(f'<th scope="col"{f" style=width:{w}" if w else ""}{f" class={c}" if c else ""}><span>{h}</span></th>' for h, w, c in heads)
    body = []
    for i, r in enumerate(rows):
        cells = ''.join(f'<td{f" class={heads[j][2]}" if heads[j][2] else ""}>{c}</td>' for j, c in enumerate(r))
        body.append(f'<tr{" class=is-selected" if i == sel else ""}>{cells}</tr>')
    return (f'<div class="fl-table-wrap"><table class="fl-table" style="width:100%;table-layout:fixed"><thead><tr>{th}</tr></thead>'
            f'<tbody>{"".join(body)}</tbody></table></div>')


def card(title, body, desc='', end='', flush=False, foot=''):
    d = f'<p class="fl-card__desc">{desc}</p>' if desc else ''
    head = f'<div class="fl-card__header"><div><h2 class="fl-card__title">{title}</h2>{d}</div>{end}</div>' if title else ''
    inner = body if flush else f'<div class="fl-card__body">{body}</div>'
    f = f'<div class="r10-cardfoot">{foot}</div>' if foot else ''
    return f'<section class="fl-card{" fl-card--flush" if flush else ""}" style="overflow:hidden">{head}{inner}{f}</section>'


def stack(*parts):
    return f'<div class="r10-page"><div class="r10-stack">{"".join(parts)}</div></div>'


def with_rail(main, rail, label='Details'):
    return (f'<div class="r10-page"><div class="r10-cols"><div class="r10-main">{main}</div>'
            f'<aside class="r10-rail" aria-label="{label}">{rail}</aside></div></div>')


def cell2(title, meta, mono=False, href=None):
    t_cls = 'fl-cell__title' + (' fl-mono' if mono else '')
    tt = f'<a class="{t_cls} r10-cell-link" href="{href}">{title}</a>' if href else f'<span class="{t_cls}">{title}</span>'
    return f'<div class="fl-cell__stack">{tt}<span class="fl-cell__meta">{meta}</span></div>'


def muted(s):
    return f'<span class="fl-muted">{s}</span>'


def mono(s):
    return f'<span class="fl-mono">{s}</span>'


def page_board(t, group, item, crumbs_, body, end=None, mb=None):
    return shell(t, sidebar(t, group, item), panehead(*crumbs_, end=end) + body, mobile=mb or mobilebar('Street Lights', item))


def pager(shown, total):
    return (f'<div class="r10-pager"><span>{shown}</span><span class="r10-grow"></span>'
            f'{btn("Previous", "secondary", "sm", extra=" disabled")}{btn("Next", "secondary", "sm")}</div>')


# ================================================================= 10B Devices, as a page
FLEET_ROWS = [('SL-GW-0117', 'offline', 'sl-gateway', 'Clifton, Karachi', '2.4.0', '3 h ago'),
              ('SL-LT-1873', 'offline', 'sl-lamp', 'Clifton, Karachi', '2.4.0', '3 h ago'),
              ('SL-LT-1880', 'offline', 'sl-lamp', 'Clifton, Karachi', '2.4.0', '3 h ago'),
              ('SL-LT-0418', 'offline', 'sl-lamp', 'Model Town, Lahore', '2.3.2', '2 d ago'),
              ('SL-GW-0098', 'online', 'sl-gateway', 'Mall Road, Lahore', '2.4.1', '4 s ago'),
              ('SL-GW-0102', 'online', 'sl-gateway', 'Mall Road, Lahore', '2.4.1', '6 s ago'),
              ('SL-GW-0141', 'online', 'sl-gateway', 'Gulberg III, Lahore', '2.4.1', '2 s ago'),
              ('SL-LT-2207', 'online', 'sl-lamp', 'Mall Road, Lahore', '2.4.1', '12 s ago'),
              ('SL-LT-2208', 'online', 'sl-lamp', 'Mall Road, Lahore', '2.4.1', '9 s ago'),
              ('SL-LT-2211', 'online', 'sl-lamp', 'Mall Road, Lahore', '2.4.0', '21 s ago'),
              ('SL-LT-2230', 'online', 'sl-lamp', 'Gulberg III, Lahore', '2.4.0', '7 s ago'),
              ('SL-LT-2231', 'online', 'sl-lamp', 'Gulberg III, Lahore', '2.4.0', '15 s ago')]


def board_devices(t):
    acts = f'{btn("Claim codes", "secondary", ic="ticket")}{btn("Add devices", "primary", ic="plus")}'
    head = page_head('Devices', '312 devices: 298 online, 9 offline and 5 waiting to join.', acts)
    wait_rows = [[f'<span class="r10-devcell">{state_icon("waiting")}{mono(h)}</span>', mono(c), mono(fp), muted('18 min ago'),
                  f'<div class="r10-actions">{btn("Reject", "ghost", "sm")}{btn("Approve", "secondary", "sm", ic="check")}</div>']
                 for (h, fp), c in zip(WAITING, ['K7Q-4MX', 'K7Q-4MY', 'K7Q-4MZ', 'K7Q-4N0', 'K7Q-4N1'])]
    waiting = card('Waiting to join', table([('Device', '20%', ''), ('Claim code', '16%', ''), ('Key fingerprint', '24%', ''), ('Requested', '16%', ''),
                                             ('Decision', '24%', 'fl-right')], wait_rows),
                   desc='Match the fingerprint to the one the device prints on its console before you let it in.',
                   end=btn('Approve all 5', 'secondary', 'sm'), flush=True)
    rows = []
    for hid, st, ty, site, fw, seen in FLEET_ROWS:
        href = t.link('R10-Device') if hid == 'SL-GW-0141' else '#'
        rows.append([f'<a class="r10-devcell" href="{href}">{state_icon(st)}{mono(hid)}</a>', mono(ty), site,
                     f'<span class="r10-fw">{fw}</span>',
                     f'<span class="{"r10-err" if st == "offline" else "fl-muted"} fl-num">{seen}</span>'])
    tools = toolbar(search_box('Search ID, site or firmware', '300px'), select('Type', 'All types', '150px'), select('Status', 'Any status', '150px'),
                    end=segmented('Show', ['All 312', 'Online 298', 'Offline 9'], 'All 312'))
    fleet = (f'<section class="fl-card" aria-label="Fleet" style="overflow:hidden">{tools}'
             f'{table([("Device", "22%", ""), ("Type", "18%", ""), ("Site", "30%", ""), ("Firmware", "14%", ""), ("Last seen", "16%", "fl-right")], rows, sel=6)}'
             f'{pager("12 of 307 approved devices, offline first", 307)}</section>')
    return page_board(t, 'fleet', 'Devices', ('Fleet', 'Devices'), stack(head, waiting, fleet))


def board_device(t):
    end = (f'<span class="fl-faint type-caption fl-num" style="margin-right:4px">3 of 298</span>'
           f'<button type="button" class="r10-iconbtn" aria-label="Previous device">{I("chevron-up", 14)}</button>'
           f'<button type="button" class="r10-iconbtn" aria-label="Next device">{I("chevron-down", 14)}</button>'
           f'<span class="r10-vsep" aria-hidden="true"></span><button type="button" class="fl-ask">{I("sparkle", 14)}Ask Floor</button>')
    health = (f'<section aria-labelledby="h-health"><div class="r10-sechead"><h2 class="type-heading" id="h-health">Health</h2>'
              f'<span class="r10-sechead__end">Reported 2 s ago</span></div>{health_strip()}</section>')
    main = f'{device_head(t, compact=True)}{health}{conn_bar()}<div class="r10-grid2">{telemetry_card()}{events_card()}</div>'
    details = props([('Type', mono('sl-gateway')), ('Firmware', '2.4.1 · wave 1'), ('Site', 'Gulberg III, Lahore'), ('Serves', '46 lamps'),
                     ('Joined', '12 Oct 2026'), ('Claimed', f'with {mono("K2D-91A")}')])
    ident = props([('Device ID', mono('dev_01J8ZK4M7Q2V')), ('Key', mono('SHA256:3f9a 1c0e…')), ('Token', 'Renews hourly'), ('Topics', mono('sl/SL-GW-0141/#'))])
    upd = ''.join(f'<div class="r10-prop"><dt>{v}</dt><dd>{muted(w)}</dd></div>' for v, w in [('2.4.1', 'Today 08:20'), ('2.4.0', '28 Nov'), ('2.3.2', '12 Oct')])
    danger = (f'<p class="type-caption fl-muted" style="margin:0 0 10px">Revoking stops it connecting at once. Deleting removes its record.</p>'
              f'<div style="display:flex;gap:8px">{btn("Revoke", "danger-outline", "sm")}{btn("Delete", "ghost", "sm")}</div>')
    rail = (rail_section('Details', details, f'<a class="r10-link type-caption" href="#">Edit</a>') + rail_section('Identity', ident) +
            rail_section('Update history', f'<dl class="r10-props">{upd}</dl>') + rail_section('Danger zone', danger))
    return page_board(t, 'fleet', 'Devices', ('Fleet', 'Devices', 'SL-GW-0141'), with_rail(main, rail, 'Device details'), end=end,
                      mb=mobilebar('SL-GW-0141', 'Devices', left='arrow-left', right='ellipsis', right_label='More actions'))


# ================================================================= 10D Deploys, as a page, and one deploy
def deploys_rows(t):
    rows = []
    for tg, kind, env, sha, msg, who, st, note, when, sel in DEPLOYS:
        label, tone = STATUS[st]
        status = spinner_badge('Building · 48 s') if st == 'building' else (badge('Live', 'success', dot='online') if st == 'live' else badge(label, tone))
        if st == 'failed':
            where = f'<span class="r10-err">{note}</span>'
        elif '.' in note and ' ' not in note:
            where = f'<a class="r10-link--brand r10-ellipsis" href="#">{note}</a>'
        elif st == 'building':
            where = f'<span class="fl-muted">Step 3 of 6 · 4e1c9a2 serves until it passes</span>'
        else:
            where = muted(note)
        env_h = (muted(env) if env == 'Production' else f'<span style="color:var(--info)">{env}</span>')
        href = t.link('R10-Deploy') if sel else '#'
        rows.append([cell2(tg, env_h, mono=True, href=href),
                     f'<div class="r10-commit"><span class="r10-commit__sha"><span class="r10-who" aria-hidden="true">{who}</span>{sha}</span><span class="r10-commit__msg">{msg}</span></div>',
                     status, where, f'<span class="fl-muted fl-num">{when}</span>'])
    return rows


def board_deploys(t):
    cards = (live_card('api', 'Backend', '<span class="fl-mono">4e1c9a2</span> · 2 h ago', '<a href="#">lights.yarrel.com/api</a>') +
             live_card('dashboard', 'Site', '<span class="fl-mono">91b07d3</span> · yesterday', '<a href="#">lights.yarrel.com</a>') +
             live_card('alerts', 'App', 'serving <span class="fl-mono">7a2f310</span>', '<a href="#">See why c81d2e4 failed</a>', failed=True))
    head = page_head('Deploys', 'Sites and apps, shipped from GitHub: each push to <span class="fl-mono">main</span> goes live.',
                     f'{btn("Variables", "secondary", ic="variable")}{btn("Repository", "secondary", lg="github")}')
    tools = toolbar(search_box('Commit, message or target', '300px'), segmented('Environment', ['All', 'Production', 'Previews'], 'All'))
    heads = [('Target', '15%', ''), ('Commit', '33%', ''), ('Status', '16%', ''), ('Where', '28%', ''), ('When', '8%', 'fl-right')]
    tbl = f'<section class="fl-card" aria-label="Deployments" style="overflow:hidden">{tools}{table(heads, deploys_rows(t), sel=0)}</section>'
    live = (f'<section aria-labelledby="h-live"><div class="r10-sechead"><h2 class="type-heading" id="h-live">Live now</h2>'
            f'<span class="r10-sechead__meta">3 targets in floor.toml</span><span class="r10-sechead__end">46 deploys this month</span></div>'
            f'<div class="r10-livecards">{cards}</div></section>')
    return page_board(t, 'code', 'Deploys', ('Code', 'Deploys'), stack(head, live, tbl))


def board_deploy(t):
    acts = f'{btn("Cancel", "danger-outline", ic="circle-stop")}{btn("Download log", "secondary", ic="download")}'
    head = page_head(mono('api'), 'Production · <span class="fl-mono">5d3a8f0</span> Dim lights 20 minutes before sunrise · <span class="fl-mono">main</span>',
                     acts, after_title=' ' + spinner_badge('Building · 48 s'))
    steps = [('done', 'circle-check', 'Cloned yarrel/street-lights', '2 s'), ('done', 'circle-check', 'Restored the build cache', '1 s'),
             ('now', 'loader-circle', 'Building with <span class="fl-mono">cargo build --release</span>', '45 s'),
             ('next', 'circle', 'Migrations, with <span class="fl-mono">--migrate</span>', ''),
             ('next', 'circle', 'Health check on <span class="fl-mono">/api/health</span>', ''), ('next', 'circle', 'Live at lights.yarrel.com/api', '')]
    st = ''.join(f'<li class="is-{s}">{I(ic, 16)}<span>{lbl}</span><span>{d}</span></li>' for s, ic, lbl, d in steps)
    steps_card = card('Steps', f'<ol class="r10-steps">{st}</ol>', end=muted('4e1c9a2 serves until this passes'))
    log = (f'<section class="fl-terminal" aria-label="Deploy log"><div class="fl-terminal__bar"><span class="r10-live-dot" aria-hidden="true"></span><strong>Deploy log</strong>'
           f'<span class="t-dim" style="color:#7a7f87">streaming</span><span class="r10-term__tools">'
           f'<button type="button" class="r10-iconbtn" aria-label="Copy the log">{I("copy", 14)}</button></span></div>'
           f'<div class="fl-terminal__screen" role="log" style="min-height:300px">{DEPLOY_LOG}</div></section>')
    main = f'{head}{steps_card}{log}'
    what = props([('Target', f'{mono("api")} · Backend'), ('Environment', 'Production'), ('Commit', f'{mono("5d3a8f0")} on {mono("main")}'),
                  ('Started', '48 s ago, by Ali'), ('From', 'A push to main'), ('GitHub', '<a class="r10-link" href="#">The CI run</a>')])
    hist = ''.join(f'<div class="r10-prop"><dt>{mono(s)}</dt><dd>{b}<span class="fl-faint">{w}</span></dd></div>' for s, b, w in
                   [('5d3a8f0', spinner_badge('Building'), 'now'), ('4e1c9a2', badge('Live', 'success', dot='online'), '2 h'),
                    ('2f7c0e9', badge('Replaced', 'neutral'), '12 Dec'), ('8a01f4b', badge('Replaced', 'neutral'), '9 Dec')])
    roll = (f'<p class="type-caption fl-muted" style="margin:0 0 10px">If 5d3a8f0 goes wrong after it’s live, serve 4e1c9a2 again in one click.</p>'
            f'{btn("Serve 4e1c9a2 again", "secondary", "sm", ic="undo-2", extra=" disabled")}')
    rail = rail_section('This deployment', what) + rail_section('api in production', f'<dl class="r10-props">{hist}</dl>') + rail_section('Roll back', roll)
    return page_board(t, 'code', 'Deploys', ('Code', 'Deploys', 'api · 5d3a8f0'), with_rail(main, rail, 'Deployment'))


# ================================================================= Fleet: Map
def fleet_map_svg():
    import random
    rnd = random.Random(7)
    W, H = 1180, 840
    roads = [  # (points, width) in map pixels: Lahore, around Gulberg III and Mall Road
        ([(0, 560), (300, 520), (620, 470), (900, 430), (1180, 400)], 9),     # Main Boulevard
        ([(160, 0), (230, 260), (300, 520), (360, 840)], 7),                  # Ferozepur Road
        ([(560, 0), (590, 240), (620, 470), (660, 840)], 7),                  # Jail Road
        ([(0, 250), (230, 260), (590, 240), (1180, 210)], 6),                 # Mall Road
        ([(300, 520), (420, 700), (700, 760), (1180, 720)], 5),
        ([(620, 470), (760, 600), (900, 640)], 4), ([(900, 430), (960, 120)], 4), ([(80, 700), (300, 520)], 4),
    ]
    def path(pts):
        return 'M' + ' L'.join(f'{x},{y}' for x, y in pts)
    road_svg = ''.join(f'<path d="{path(p)}" class="r10-map__road" style="stroke-width:{w}"/>' for p, w in roads)
    zones = [('Mall Road', [(120, 170), (700, 150), (720, 330), (140, 345)]),
             ('Gulberg III', [(470, 380), (860, 350), (900, 600), (520, 640)]),
             ('Model Town', [(220, 620), (480, 660), (440, 820), (180, 800)])]
    zone_svg = ''.join(f'<path d="{path(p)} Z" class="r10-map__zone"/><text x="{p[0][0] + 14}" y="{p[0][1] + 24}" class="r10-map__zlabel">{n}</text>'
                       for n, p in zones)
    dots = []
    def along(pts, n, off=False):
        for _ in range(n):
            i = rnd.randrange(len(pts) - 1)
            (x1, y1), (x2, y2) = pts[i], pts[i + 1]
            f = rnd.random()
            x, y = x1 + (x2 - x1) * f + rnd.uniform(-9, 9), y1 + (y2 - y1) * f + rnd.uniform(-9, 9)
            dots.append(f'<circle cx="{x:.0f}" cy="{y:.0f}" r="3.2" class="r10-map__lamp{" is-off" if off else ""}"/>')
    for p, _ in roads[:5]:
        along(p, 26)
    along(roads[4][0], 2, off=True)
    gws = [(610, 470, 'on'), (310, 255, 'on'), (560, 238, 'on'), (330, 700, 'on'), (900, 432, 'on'), (225, 262, 'on')]
    gw_svg = ''.join(f'<rect x="{x - 7}" y="{y - 7}" width="14" height="14" rx="4" class="r10-map__gw"/>' for x, y, _ in gws)
    sel = '<circle cx="610" cy="470" r="22" class="r10-map__ring"/><rect x="601" y="461" width="18" height="18" rx="5" class="r10-map__gw is-sel"/>'
    return (f'<svg class="r10-map__svg" viewBox="0 0 {W} {H}" preserveAspectRatio="xMidYMid slice" role="img" '
            f'aria-label="Map of Lahore: Mall Road, Gulberg III and Model Town, with gateways and lamps">'
            f'<rect width="{W}" height="{H}" class="r10-map__ground"/>{zone_svg}{road_svg}{"".join(dots)}{gw_svg}{sel}</svg>')


def board_map(t):
    tl = (f'<div class="r10-map__tl"><div class="r10-floatbar">{search_box("Find a device", "220px")}'
          f'<span class="r10-vsep" aria-hidden="true"></span>'
          f'<button type="button" class="r10-chip is-on">{I("router", 13)}sl-gateway <span>16</span></button>'
          f'<button type="button" class="r10-chip is-on">{I("lightbulb", 13)}sl-lamp <span>296</span></button></div></div>')
    tr = (f'<div class="r10-map__tr"><div class="r10-floatbar r10-floatbar--col">'
          f'<button type="button" class="r10-iconbtn" aria-label="Zoom in">{I("plus", 15)}</button>'
          f'<button type="button" class="r10-iconbtn" aria-label="Zoom out">{I("minus", 15) if "minus" in __import__("fl").ICONS else "−"}</button>'
          f'<button type="button" class="r10-iconbtn" aria-label="Fit all devices">{I("crosshair", 15)}</button></div>'
          f'<div class="r10-floatbar r10-floatbar--col"><button type="button" class="r10-iconbtn" aria-label="Map layers">{I("layers", 15)}</button></div></div>')
    pop = (f'<div class="r10-map__pop" style="left:calc(51.7% + 26px);top:calc(56% - 64px)"><div class="r10-map__pophead">{state_icon("online")}'
           f'<b class="fl-mono">SL-GW-0141</b>{badge("Online", "success")}<button type="button" class="r10-iconbtn" aria-label="Close">{I("x", 13)}</button></div>'
           f'{props([("Position", mono("31.5204, 74.3587")), ("Geofence", "Inside Gulberg III"), ("Serves", "46 lamps, 1 dark"), ("Rules", "2 watch it")])}'
           f'<div class="r10-map__popfoot">{btn("Trail, today", "ghost", "sm", ic="route")}{btn("Open", "secondary", "sm", href=t.link("R10-Device"))}</div></div>')
    bl = (f'<div class="r10-map__bl"><div class="r10-floatcard"><div class="r10-floatcard__head">{I("triangle-alert", 14)}<b>Needs you</b></div>'
          f'<a class="r10-floatcard__row" href="#">{state_icon("offline")}<span>9 offline in Clifton, Karachi</span><span class="fl-faint">off this view</span></a>'
          f'<a class="r10-floatcard__row" href="#">{state_icon("offline")}<span>SL-LT-0418 in Model Town</span><span class="fl-faint">2 d</span></a>'
          f'<div class="r10-floatcard__foot">Crossings into a geofence run its rules.</div></div></div>')
    br = (f'<div class="r10-map__br">{segmented("Basemap", ["Light", "Dark"], "Light" if t.light else "Dark")}'
          f'<span class="r10-map__attr">OpenFreeMap © OpenStreetMap</span></div>')
    body = f'<div class="r10-map">{fleet_map_svg()}{tl}{tr}{pop}{bl}{br}</div>'
    return page_board(t, 'fleet', 'Map', ('Fleet', 'Map'), body)


# ================================================================= Fleet: Types
TYPE_TOML = '''<span class="t-key">name</span> = <span class="t-str">"Street light gateway"</span>
<span class="t-key">version</span> = <span class="t-num">3</span>

<span class="t-sec">[telemetry.lamps_on]</span>
<span class="t-key">type</span> = <span class="t-str">"int"</span>
<span class="t-key">expect</span> = [<span class="t-num">0</span>, <span class="t-num">64</span>]

<span class="t-sec">[telemetry.mains_v]</span>
<span class="t-key">unit</span> = <span class="t-str">"V"</span>
<span class="t-key">expect_on</span> = [<span class="t-num">207</span>, <span class="t-num">253</span>]
<span class="t-key">alert_under</span> = <span class="t-num">190</span>
<span class="t-key">alert_for</span> = <span class="t-str">"5m"</span>

<span class="t-sec">[settings.report_every]</span>
<span class="t-key">type</span> = <span class="t-str">"duration"</span>
<span class="t-key">default</span> = <span class="t-str">"30s"</span>
<span class="t-key">range</span> = [<span class="t-str">"10s"</span>, <span class="t-str">"10m"</span>]

<span class="t-sec">[commands.dim]</span>
<span class="t-key">args</span> = [
  <span class="t-str">"zone: text"</span>,
  <span class="t-str">"level: int 0..100"</span>,
]
<span class="t-key">timeout</span> = <span class="t-str">"10s"</span>'''


def type_tabs(on):
    return ('<div class="r10-pilltabs" role="tablist" aria-label="Types">' + ''.join(
        f'<button type="button" class="r10-pill" role="tab" aria-selected="{"true" if k == on else "false"}">{mono(k)} <span>{n}</span></button>'
        for k, n in [('sl-gateway', 16), ('sl-lamp', 296), ('sl-cabinet', 0)]) + '</div>')


def board_types(t):
    head = page_head('Types', 'What each kind of device reports, what Floor can set on it, and the commands it takes. One TOML file per type.',
                     f'{btn("Write a type", "primary", ic="plus")}')
    tel = table([('Field', '20%', ''), ('Unit', '10%', ''), ('Type', '10%', ''), ('Expected', '24%', ''), ('Fleet median now', '20%', ''), ('', '16%', 'fl-right')],
                [[mono('lamps_on'), muted('—'), mono('int'), '0 to 64', '46', muted('16 report')],
                 [mono('mains_v'), 'V', mono('float'), '207 to 253 when on · alert under 190 for 5 m', '229', muted('16 report')],
                 [mono('lux'), 'lux', mono('float'), muted('Any'), '3', muted('16 report')],
                 [mono('door'), muted('—'), mono('bool'), muted('Any'), 'closed', muted('16 report')],
                 [mono('rssi_dbm'), 'dBm', mono('int'), '−90 to −30', '−63', muted('Floor fills it')]])
    sets = table([('Setting', '24%', ''), ('Default', '18%', ''), ('Allowed', '30%', ''), ('Asked for and reported back', '28%', '')],
                 [[mono('report_every'), '30 s', '10 s to 10 min', '16 of 16 match'], [mono('dim_level'), '100', '0 to 100', '15 of 16 match · 1 offline']])
    cmds = table([('Command', '20%', ''), ('Args', '34%', ''), ('Timeout', '14%', ''), ('Notes', '32%', '')],
                 [[mono('dim'), mono('zone: text, level: int 0..100'), '10 s', muted('Logged on the device page')],
                  [mono('reboot'), mono('delay_s: int 0..600'), '5 min', muted('Asks you to confirm')], [mono('ping'), muted('—'), '5 s', '']])
    main = (f'{head}{type_tabs("sl-gateway")}{card("Telemetry fields", tel, flush=True, end=muted("5 fields"))}'
            f'{card("Settings", sets, flush=True, end=muted("2 settings"))}{card("Commands", cmds, flush=True, end=muted("3 commands"))}')
    file_ = (f'<section class="fl-terminal r10-file" aria-label="types/sl-gateway.toml"><div class="fl-terminal__bar"><strong>types/sl-gateway.toml</strong>'
             f'<span class="r10-term__tools"><button type="button" class="r10-iconbtn" aria-label="Copy">{I("copy", 14)}</button></span></div>'
             f'<pre class="fl-terminal__screen r10-typefile">{TYPE_TOML}</pre></section>')
    hist = ''.join(f'<li><span class="r10-vhist__v">v{v}</span><span class="r10-vhist__body"><span>{w}</span><span class="r10-vhist__when">{when}</span></span></li>' for v, when, w in
                   [('3', 'Today 09:12 · Ali', f'Added {mono("rssi_dbm")}'), ('2', '28 Nov · Ali', f'Renamed {mono("lamp_w")} to {mono("lamps_on")}'), ('1', '12 Oct · Ali', 'First version')])
    rail = (rail_section('Type file', file_ + f'<div style="display:flex;gap:8px;margin-top:var(--space-3)">{btn("Edit", "secondary", "sm", ic="pencil")}</div>') +
            rail_section('Version history', f'<ol class="r10-vhist">{hist}</ol>') +
            rail_section('Used by', props([('Devices', '16 gateways'), ('Rules', '3 read its fields'), ('Releases', f'{mono("2.4.1")} targets it')])))
    return page_board(t, 'fleet', 'Types', ('Fleet', 'Types'), with_rail(main, rail, 'Type file'))


# ================================================================= Fleet: Telemetry
MAINS = [229, 230, 230, 229, 228, 226, 223, 219, 216, 215, 217, 220, 223, 226, 228, 229, 230, 231, 231, 232, 232, 231, 231, 230,
         230, 231, 231, 232, 232, 231, 230, 229, 228, 228, 229, 229, 228, 227, 228, 229, 229, 230, 229, 229, 228, 229, 229, 229, 229]


def board_telemetry(t):
    head = page_head('Telemetry', 'What devices report, over time.', f'{btn("Open in SQL editor", "secondary", ic="code-xml", href=t.link("R10-Sql"))}')
    q = toolbar(select('Metric', f'{mono("mains_v")} · V', '170px'), select('Aggregate', 'avg', '90px'), select('Group by', 'No grouping', '150px'),
                select('Type', mono('sl-gateway'), '160px'), f'<button type="button" class="r10-chip">{I("plus", 13)}Label</button>',
                end=segmented('Range', ['1 h', '24 h', '7 d', '30 d'], '24 h'))
    xl = [(0, '14:30'), (25, '20:30'), (50, '02:30'), (75, '08:30'), (100, 'Now')]
    chart = area_chart('g-mains', MAINS, 205, 240, [210, 220, 230], limit=207, limit_label='207 V, low end of expected', xlabels=xl,
                       cursor=(9, '19:00 yesterday', '215 V avg'), h=220)
    chart_card = (f'<section class="fl-card" aria-label="Chart" style="overflow:hidden">{q}<div class="fl-card__body">'
                  f'<div class="r10-sechead"><h2 class="type-heading">Mains voltage, average of 16 gateways</h2>'
                  f'<span class="r10-sechead__end">Evening peak dips to 215 V, every day this week</span></div>{chart}</div></section>')
    latest = table([('Field', '20%', ''), ('Reporting', '16%', ''), ('Avg now', '14%', 'fl-right'), ('Lowest', '18%', 'fl-right'), ('Highest', '18%', 'fl-right'), ('vs last week', '14%', 'fl-right')],
                   [[mono('mains_v'), '16 of 16', '229 V', f'226 V {muted("GW-0098")}', f'232 V {muted("GW-0141")}', '<span class="fl-muted">same</span>'],
                    [mono('lamps_on'), '16 of 16', '46', f'38 {muted("GW-0102")}', f'48 {muted("GW-0141")}', '<span class="fl-muted">same</span>'],
                    [mono('lux'), '16 of 16', '3', f'1 {muted("GW-0117")}', f'9 {muted("GW-0098")}', '<span style="color:var(--success)">darker</span>'],
                    [mono('rssi_dbm'), '16 of 16', '−63', f'−79 {muted("GW-0117")}', f'−52 {muted("GW-0102")}', '<span class="r10-err" style="margin:0">−4 dB</span>']])
    sql = ('<pre class="fl-code r10-cmd" style="font-size:12px;line-height:19px">select time_bucket(\'30 minutes\', at) as t, avg(mains_v)\n'
           'from telemetry_5m where type = \'sl-gateway\' and at > now() - interval \'24 hours\'\ngroup by t order by t;'
           f'<button type="button" class="fl-code__copy" aria-label="Copy the SQL">{I("copy", 14)}</button></pre>')
    main = (f'{head}{chart_card}{card("Latest values", latest, desc="Last report from each device, averaged.", flush=True)}'
            f'{card("The same query as SQL", sql, end=btn("Open in SQL editor", "ghost", "sm", href=t.link("R10-Sql")))}')
    keep = props([('Raw readings', '7 days'), ('5 min rollups', '90 days'), ('Hourly rollups', 'Forever')])
    rail = (rail_section('How long telemetry is kept', keep + '<p class="type-caption fl-muted" style="margin:var(--space-2) 0 0">Raw readings are every report as the device sent it. Rollups keep avg, min, max and count per device.</p>') +
            rail_section('This week', props([('Reports', '4.8 M'), ('Per device', 'every 30 s'), ('Storage', '1.2 GB of telemetry')])))
    return page_board(t, 'fleet', 'Telemetry', ('Fleet', 'Telemetry'), with_rail(main, rail, 'Telemetry storage'))


# ================================================================= Fleet: Releases and one rollout
def board_releases(t):
    head = page_head('Releases', 'Firmware and models for Street Lights. Floor checks each file’s signature before any device gets it.',
                     btn('Upload with the CLI', 'secondary', ic='cloud-upload'))
    def prog(p, tone='brand'):
        return f'<div class="r10-prog"><span style="width:{p}%;background:var(--{tone})"></span></div>'
    rows = [[cell2(f'{mono("sl-gateway")} 2.4.1', 'Dimming before sunrise', href=t.link('R10-Release')), 'Firmware', badge('stable', 'neutral'),
             f'{I("badge-check", 14, style="color:var(--success)")} ci-2026', f'<div class="fl-cell__stack" style="gap:6px">{prog(31)}<span class="fl-cell__meta">Ring 2 of 3 · 5 of 16 installed</span></div>', muted('Today 08:02')],
            [cell2(f'{mono("sl-lamp")} 1.8.2', 'Smoother fade'), 'Firmware', badge('stable', 'neutral'), f'{I("badge-check", 14, style="color:var(--success)")} ci-2026',
             f'<div class="fl-cell__stack" style="gap:6px">{prog(100, "success")}<span class="fl-cell__meta">Done · 296 of 296</span></div>', muted('9 Dec')],
            [cell2(f'{mono("sl-gateway")} 2.5.0-rc1', 'MQTT batching'), 'Firmware', badge('beta', 'info'), f'{I("badge-check", 14, style="color:var(--success)")} ci-2026',
             muted('Not rolled out'), muted('Yesterday')],
            [cell2(f'{mono("sl-gateway")} fault-model 4', 'Predicts lamp failures'), 'Model', badge('stable', 'neutral'), f'{I("badge-check", 14, style="color:var(--success)")} ml-2026',
             f'<div class="fl-cell__stack" style="gap:6px">{prog(100, "success")}<span class="fl-cell__meta">Done · 16 of 16</span></div>', muted('2 Dec')],
            [cell2(f'{mono("sl-gateway")} 2.4.0', 'Report battery in percent'), 'Firmware', badge('stable', 'neutral'), f'{I("badge-check", 14, style="color:var(--success)")} ci-2026',
             f'<div class="fl-cell__stack" style="gap:6px">{prog(100, "success")}<span class="fl-cell__meta">Done, replaced by 2.4.1</span></div>', muted('28 Nov')]]
    rel = (f'<section class="fl-card" aria-label="Releases" style="overflow:hidden">{toolbar(segmented("Kind", ["All", "Firmware", "Models"], "All"))}'
           f'{table([("Release", "26%", ""), ("Kind", "11%", ""), ("Channel", "10%", ""), ("Signature", "14%", ""), ("Rollout", "26%", ""), ("Uploaded", "13%", "fl-right")], rows, sel=0)}</section>')
    keys_ = table([('Name', '24%', ''), ('Fingerprint (SHA-256)', '40%', ''), ('Added', '16%', ''), ('', '20%', 'fl-right')],
                  [[mono('ci-2026'), mono('9c41 07ae 5b3d 22f1 …'), muted('3 Jan'), btn('Retire', 'ghost', 'sm')],
                   [mono('ml-2026'), mono('41d0 c8e2 9a77 0b15 …'), muted('20 Nov'), btn('Retire', 'ghost', 'sm')],
                   [f'{mono("ci-2025")} {badge("Retired", "neutral")}', mono('e2b8 1f04 6c9d 7a30 …'), muted('2 Jan 2025'), '']])
    cli = ('<pre class="fl-code r10-cmd">floor releases upload sl sl-gateway 2.4.2 firmware.bin \\\n  --sig firmware.sig --channel stable'
           f'<button type="button" class="fl-code__copy" aria-label="Copy command">{I("copy", 14)}</button></pre>')
    return page_board(t, 'fleet', 'Releases', ('Fleet', 'Releases'),
                      stack(head, rel, card('Signing keys', keys_, desc='Releases must be signed with one of these keys. Add one with the CLI.', flush=True,
                                            end=btn('Add a key', 'secondary', 'sm', ic='plus')), card('Upload the next one', cli)))


def board_release(t):
    acts = f'{btn("Pause", "secondary", ic="pause")}{btn("Skip the soak", "secondary", ic="chevrons-right" if "chevrons-right" in __import__("fl").ICONS else "play")}{btn("Abort", "danger-outline")}'
    head = page_head(f'{mono("sl-gateway")} 2.4.1', 'Firmware · stable · Dimming before sunrise. Started today 08:10 by Ali.', acts,
                     after_title=' ' + spinner_badge('In progress'))
    rings = [('Ring 1', '5%', '1 gateway', 'Done', 'success', '08:10 to 08:20 · 0 failed', 100),
             ('Ring 2', '25%', '4 gateways', 'Soaking', 'info', 'Installed 08:40 · next ring in 1 h 12 m', 100),
             ('Ring 3', '100%', '11 gateways', 'Waiting', 'neutral', 'Starts after the soak', 0)]
    rc = ''.join(f'<div class="r10-rring"><div class="r10-rring__top"><b>{n}</b>{badge(s, tone)}</div><span class="r10-rring__sub">{p} · {d}</span>'
                 f'<div class="r10-prog"><span style="width:{w}%;background:var(--{"success" if s == "Done" else "info" if w else "faint"})"></span></div>'
                 f'<span class="r10-rring__meta">{m}</span></div>' for n, p, d, s, tone, m, w in rings)
    stats = strip([('Installed', '5', 'of 16', 'None failed', '', None), ('Failure rate', '0', '%', 'Pauses itself at 2%', 'success', None),
                   ('Report within', '30', 'min', 'or it counts as failed', '', None), ('Soak', '2', 'h', 'between rings', '', None)], n=4)
    devs = table([('Device', '24%', ''), ('Ring', '12%', ''), ('From', '14%', ''), ('State', '30%', ''), ('When', '20%', 'fl-right')],
                 [[f'<a class="r10-devcell" href="{t.link("R10-Device")}">{state_icon("online")}{mono("SL-GW-0141")}</a>', '1', mono('2.4.0'), badge('Installed', 'success'), muted('08:20')],
                  [f'<span class="r10-devcell">{state_icon("online")}{mono("SL-GW-0098")}</span>', '2', mono('2.4.0'), badge('Installed', 'success'), muted('08:38')],
                  [f'<span class="r10-devcell">{state_icon("online")}{mono("SL-GW-0102")}</span>', '2', mono('2.4.0'), badge('Installed', 'success'), muted('08:39')],
                  [f'<span class="r10-devcell">{state_icon("online")}{mono("SL-GW-0155")}</span>', '2', mono('2.4.0'), badge('Installed', 'success'), muted('08:40')],
                  [f'<span class="r10-devcell">{state_icon("offline")}{mono("SL-GW-0117")}</span>', '3', mono('2.4.0'), f'{badge("Waiting", "neutral")} <span class="fl-faint type-caption">offline 3 h</span>', muted('—')]])
    main = f'{head}<div class="r10-rings">{rc}</div>{stats}{card("Devices", devs, flush=True, end=muted("5 of 16 shown"))}'
    art = props([('File', mono('firmware.bin')), ('Size', '14.2 MB'), ('SHA-256', mono('b71e 03c9 …')), ('Signed by', mono('ci-2026')), ('Checked', 'Today 08:03')])
    tl = ''.join(f'<li><i style="--c:{c}"></i><div class="r10-events__text"><b>{a}</b><span>{b}</span></div></li>' for c, a, b in
                 [('var(--info)', 'Ring 2 soaking', '08:40 · 4 of 4 installed'), ('var(--success)', 'Ring 1 done', '08:20 · SL-GW-0141 reported 2.4.1'),
                  ('var(--faint)', 'Rollout started by Ali', '08:10 · rings 5, 25, 100'), ('var(--faint)', 'Signature checked', '08:03 · ci-2026')])
    rail = rail_section('Artifact', art) + rail_section('Timeline', f'<ul class="r10-events">{tl}</ul>')
    return page_board(t, 'fleet', 'Releases', ('Fleet', 'Releases', 'sl-gateway 2.4.1'), with_rail(main, rail, 'Release'))


# ================================================================= Fleet: Provisioning
def board_provisioning(t):
    head = page_head('Provisioning', 'How a new device proves it’s yours. You let devices in, or reject them, from the device list.',
                     f'{btn("Make claim codes", "secondary", ic="ticket")}{btn("New enrollment group", "primary", ic="plus")}')
    def slots(u, n):
        pct = 100 if n == '∞' else round(int(u.replace(',', '')) / int(n.replace(',', '')) * 100)
        return f'<div class="fl-cell__stack" style="gap:6px"><div class="r10-prog"><span style="width:{min(pct, 100)}%;background:var(--brand)"></span></div><span class="fl-cell__meta">{u} of {n}</span></div>'
    groups = table([('Group', '30%', ''), ('Devices prove it with', '24%', ''), ('Slots', '18%', ''), ('Device type', '14%', ''), ('', '14%', 'fl-right')],
                   [[cell2('Lamps · batch 2026-12', f'IDs starting {mono("SL-LT-33")}'), 'A claim code on the label', slots('5', '600'), mono('sl-lamp'), badge('Open', 'success')],
                    [cell2('Lamps · batch 2026-10', f'IDs starting {mono("SL-LT-2")}'), 'A claim code on the label', slots('296', '300'), mono('sl-lamp'), badge('Open', 'success')],
                    [cell2('Gateways · Acme factory', 'Any hardware ID'), 'A certificate from Acme Factory CA G2', slots('16', '∞'), mono('sl-gateway'), badge('Open', 'success')],
                    [cell2('Pilot · Mall Road', 'Closed after the pilot'), 'A claim code on the label', slots('12', '12'), muted('Whatever the device says'), badge('Full', 'neutral')]])
    cas = table([('Certificate authority', '34%', ''), ('Fingerprint', '30%', ''), ('Expires', '16%', ''), ('', '20%', 'fl-right')],
                [[cell2('Acme Factory CA G2', 'Signs gateway certificates'), mono('5f2a 91c0 e7d3 …'), muted('Mar 2031'), badge('Trusted', 'success')],
                 [cell2('Acme Factory CA G1', 'Old line, being replaced'), mono('a03b 6e18 22c4 …'), muted('Jun 2027'), badge('Retiring', 'warning')]])
    how = ('<ol class="r10-ol"><li>A device boots with its claim code or factory certificate and asks to join.</li>'
           '<li>Floor checks it against a group here. A claim code is used once; a certificate must chain to a trusted CA.</li>'
           '<li>It shows up in <b>Devices</b> as waiting, with a key fingerprint to compare with the device’s console.</li></ol>')
    return page_board(t, 'fleet', 'Provisioning', ('Fleet', 'Provisioning'),
                      stack(head, card('Enrollment groups', groups, flush=True, end=muted('329 of 912 slots used')),
                            card('Certificate authorities', cas, desc='Devices that join with a certificate must chain to one of these.', flush=True,
                                 end=btn('Add a certificate authority', 'secondary', 'sm', ic='plus')),
                            card('How a new device joins', how)))


# ================================================================= Fleet: Cameras
def cam_tile(name, where, state, meta, watching=0, big=False):
    tone = {'LIVE': 'success', 'WEAK': 'warning', 'OFFLINE': 'neutral', 'STARTING': 'info'}[state]
    frame_cls = 'r10-cam__frame' + (' is-off' if state == 'OFFLINE' else '') + (' is-weak' if state == 'WEAK' else '')
    inner = (f'<div class="r10-cam__msg">{I("video-off" if "video-off" in __import__("fl").ICONS else "video", 20)}<span>No picture since 11:24</span></div>'
             if state == 'OFFLINE' else '<span class="r10-cam__glow" style="left:18%;top:30%"></span><span class="r10-cam__glow" style="left:52%;top:22%"></span>'
             '<span class="r10-cam__glow" style="left:80%;top:34%"></span><span class="r10-cam__road"></span>')
    ts = '' if state == 'OFFLINE' else '<span class="r10-cam__ts">2026-12-17 14:32:08</span>'
    eye = f'<span class="r10-cam__eye">{I("eye", 12)}{watching}</span>' if watching else ''
    return (f'<figure class="r10-cam{" is-big" if big else ""}"><div class="{frame_cls}">{inner}{ts}'
            f'<span class="r10-cam__state">{badge(state.title(), tone, dot="online" if state == "LIVE" else None)}</span>{eye}</div>'
            f'<figcaption><b>{name}</b><span>{where}</span><span class="fl-faint">{meta}</span></figcaption></figure>')


def board_cameras(t):
    head = page_head('Cameras', 'This project’s cameras, streamed through Floor. Nobody outside the project can watch.',
                     f'{btn("Add a camera", "primary", ic="plus")}')
    tiles = (cam_tile('Gulberg III junction', 'Gulberg III, Lahore', 'LIVE', '1080p · 2.1 Mb/s', watching=1)
             + cam_tile('Mall Road depot', 'Mall Road, Lahore', 'LIVE', '720p · 1.4 Mb/s')
             + cam_tile('Model Town yard', 'Model Town, Lahore', 'WEAK', '720p · 0.3 Mb/s, dropping frames')
             + cam_tile('Clifton substation', 'Clifton, Karachi', 'OFFLINE', 'Its gateway SL-GW-0117 is offline'))
    grid = f'<div class="r10-camgrid">{tiles}</div>'
    who = ('<div class="r10-person"><span class="fl-avatar fl-avatar--sm">SK</span><span class="r10-vhist__body"><span>Sara Khan</span>'
           '<span class="r10-vhist__when">Gulberg III junction · 12 min</span></span></div>')
    rec = props([('Recording', 'On motion, kept 7 days'), ('Storage', '38 GB of 200 GB'), ('Server', 'MediaMTX, healthy')])
    main = f'{head}{grid}'
    rail = (rail_section('Watching now', who) + rail_section('Recordings', rec) +
            rail_section('Add from the CLI', '<pre class="fl-code r10-cmd">floor media cameras add sl \\\n  --name "Johar Town" --rtsp …</pre>'))
    return page_board(t, 'fleet', 'Cameras', ('Fleet', 'Cameras'), with_rail(main, rail, 'Cameras'))


# ================================================================= Data: Database and key-value
def board_database(t):
    acts = f'{btn("Connection details", "secondary", ic="plug")}{btn("Open SQL editor", "primary", ic="code-xml", href=t.link("R10-Sql"))}'
    head = page_head('Database and key-value', f'Postgres for Street Lights, and the key-value store your backend reads with {mono("cx.kv_get")}.', acts)
    stats = strip([('Database size', '8.6', 'GB', 'of 20 GB on your plan', '', None),
                   ('Connections', '14', 'of 60', 'api 12 · alerts 2', '', None),
                   ('Queries, p95', '42', 'ms', 'Last hour', '', None),
                   ('Last backup', 'Today', '03:00', '2.1 GB · took 4 min', 'success', None)], n=4)
    tables = table([('Table', '28%', ''), ('Rows', '15%', 'fl-right'), ('Size', '15%', 'fl-right'), ('Last 7 days', '20%', 'fl-right'), ('Vacuumed', '22%', 'fl-right')],
                   [[mono('telemetry_5m'), '41.2 M', '5.1 GB', '+310 MB', muted('Today 02:14')],
                    [mono('events'), '2.3 M', '1.4 GB', '+48 MB', muted('Today 02:20')],
                    [mono('outages'), '18,204', '6 MB', '+0.4 MB', muted('Yesterday')],
                    [mono('lights'), '296', '184 kB', muted('—'), muted('Yesterday')],
                    [mono('schedules'), '42', '48 kB', muted('—'), muted('9 Dec')],
                    [mono('zones'), '6', '32 kB', muted('—'), muted('9 Dec')]])
    kv = table([('Key prefix', '30%', ''), ('Keys', '14%', 'fl-right'), ('Size', '14%', 'fl-right'), ('Expires', '22%', ''), ('Reads / min', '20%', 'fl-right')],
               [[mono('session:'), '1,204', '3.1 MB', muted('30 days after last use'), '410'],
                [mono('lamp:*:last'), '296', '220 kB', muted('Never'), '1,850'],
                [mono('zone:*:schedule'), '6', '12 kB', muted('Never'), '96'],
                [mono('rate:sms:*'), '18', '2 kB', muted('After 1 h'), '22'],
                [mono('lock:daily-report'), '1', '—', muted('In 40 s'), '1']])
    main = (f'{head}{stats}'
            f'{card("Biggest tables", tables, desc=f"Database {mono('sl')} · role {mono('sl_app')} · Postgres 16 with PostGIS", flush=True, end=btn("All 14 tables", "ghost", "sm", href=t.link("R10-Sql")))}'
            f'{card("Key-value", kv, desc="1,525 keys · 3.3 MB, kept in Postgres and cached in Valkey.", flush=True, end=btn("Browse keys", "secondary", "sm", ic="search"))}')
    db = props([('Database', mono('sl')), ('Role', mono('sl_app')), ('Version', brand_cell('postgresql', 'Postgres 16.4')), ('Extensions', 'PostGIS, pg_trgm'), ('Your backend', f'Gets {mono("DATABASE_URL")}')])
    cache = props([('Valkey', '7.2 · 48 MB of 256 MB'), ('Hit rate', '96% last hour'), ('Apps get', mono('FLOOR_CACHE_URL'))])
    backups = props([('Runs', 'Every night at 03:00'), ('Kept', '14 days'), ('Last', 'Today · 4 min')])
    danger = (f'<p class="type-caption fl-muted" style="margin:0 0 10px">Rotating gives running deploys the new password on their next restart.</p>'
              f'<div style="display:flex;gap:8px">{btn("Rotate password", "secondary", "sm")}{btn("Delete database", "danger-outline", "sm")}</div>')
    rail = (rail_section('Database', db) + rail_section('Cache', cache) +
            rail_section('Backups', backups + f'<div style="margin-top:var(--space-3)">{btn("Restore to a time", "secondary", "sm", ic="history")}</div>') +
            rail_section('Danger zone', danger))
    return page_board(t, 'data', 'Database and key-value', ('Data', 'Database and key-value'), with_rail(main, rail, 'Database details'))


# ================================================================= Data: Files
def board_files(t):
    head = page_head('Files', f'Blob storage for Street Lights. Your backend hands out signed links with {mono("cx.upload_url")} and {mono("cx.download_url")}.',
                     btn('Upload', 'primary', ic='upload'))
    stats = strip([('Used', '31.6', 'GB', 'of 100 GB on your plan', '', None), ('Files', '12,449', '', 'in 4 folders', '', None),
                   ('Uploads today', '412', '', 'Mostly camera snapshots', '', None), ('Downloads today', '1,960', '', 'All through signed links', '', None)], n=4)
    def fold(name):
        return f'<span class="r10-devcell">{I("folder", 15, style="color:var(--muted-foreground)")}{mono(name)}</span>'
    folders = table([('Folder', '30%', ''), ('Files', '16%', 'fl-right'), ('Size', '16%', 'fl-right'), ('Deleted after', '26%', ''), ('', '12%', 'fl-right')],
                    [[fold('snapshots/'), '12,402', '31.2 GB', '30 days', btn('Open', 'ghost', 'sm')],
                     [fold('exports/'), '18', '220 MB', '90 days', btn('Open', 'ghost', 'sm')],
                     [fold('firmware/'), '9', '128 MB', muted('Kept forever'), btn('Open', 'ghost', 'sm')],
                     [fold('reports/'), '20', '6 MB', muted('Kept forever'), btn('Open', 'ghost', 'sm')]], sel=0)
    path = (f'<nav class="r10-path" aria-label="Folder">{mono("sl")}<span aria-hidden="true">/</span>{mono("snapshots")}'
            f'<span aria-hidden="true">/</span>{mono("gulberg-iii-junction")}<span aria-hidden="true">/</span></nav>')
    bar = toolbar(path, end=search_box('Find a file', '220px'))
    def fl(name):
        return f'<span class="r10-devcell">{I("file-image", 15, style="color:var(--muted-foreground)")}{mono(name)}</span>'
    files = table([('Name', '40%', ''), ('Size', '14%', 'fl-right'), ('Type', '18%', ''), ('Uploaded', '16%', ''), ('', '12%', 'fl-right')],
                  [[fl('2026-12-17T14-30.jpg'), '2.6 MB', muted('image/jpeg'), muted('14:30'), f'<button type="button" class="r10-iconbtn" aria-label="Copy a signed link">{I("link", 14)}</button>'],
                   [fl('2026-12-17T14-00.jpg'), '2.5 MB', muted('image/jpeg'), muted('14:00'), f'<button type="button" class="r10-iconbtn" aria-label="Copy a signed link">{I("link", 14)}</button>'],
                   [fl('2026-12-17T13-30.jpg'), '2.7 MB', muted('image/jpeg'), muted('13:30'), f'<button type="button" class="r10-iconbtn" aria-label="Copy a signed link">{I("link", 14)}</button>'],
                   [fl('2026-12-17T13-00.jpg'), '2.6 MB', muted('image/jpeg'), muted('13:00'), f'<button type="button" class="r10-iconbtn" aria-label="Copy a signed link">{I("link", 14)}</button>']])
    browse = f'<section class="fl-card fl-card--flush" style="overflow:hidden" aria-label="Files in the folder">{bar}{files}{pager("4 of 3,102 files, newest first", 3102)}</section>'
    main = f'{head}{stats}{card("Folders", folders, flush=True)}{browse}'
    rules = ''.join(f'<li><span class="r10-vhist__v">{I("timer", 14)}</span><span class="r10-vhist__body"><span>{mono(p)}</span><span class="r10-vhist__when">{w}</span></span></li>'
                    for p, w in [('snapshots/', 'Deleted 30 days after upload'), ('exports/', 'Deleted 90 days after upload')])
    rail = (rail_section('Lifecycle rules', f'<ol class="r10-vhist">{rules}</ol><div style="margin-top:var(--space-3)">{btn("Add a rule", "secondary", "sm", ic="plus")}</div>') +
            rail_section('Signed links', props([('Upload links', 'Last 15 min'), ('Download links', 'Last 1 h'), ('Made by', 'Your backend only')])) +
            rail_section('Counting', '<p class="type-caption fl-muted" style="margin:0">Floor counts usage every 15 minutes. Last count 14:30.</p>'))
    return page_board(t, 'data', 'Files', ('Data', 'Files'), with_rail(main, rail, 'Storage details'))


# ================================================================= Data: Queues and schedules
def board_queues(t):
    head = page_head('Queues and schedules', f'Jobs your backend queues with {mono("cx.enqueue")}, and schedules that queue them on time.',
                     btn('New schedule', 'secondary', ic='plus'))
    def wait(n, extra=''):
        return f'{n}{f" <span class=fl-faint>· {extra}</span>" if extra else ""}'
    queues = table([('Queue', '28%', ''), ('Waiting', '22%', ''), ('Done 24 h', '16%', 'fl-right'), ('Failed', '14%', 'fl-right'), ('Workers', '10%', 'fl-right'), ('', '10%', 'fl-right')],
                   [[mono('alerts.send'), wait('0'), '1,204', '0', '4', btn('Jobs', 'ghost', 'sm')],
                    [mono('outage.check'), wait('0', '1 in flight'), '2,880', '<b style="color:var(--destructive);font-weight:500">2</b>', '4', btn('Jobs', 'ghost', 'sm')],
                    [mono('firmware.notify'), wait('3', 'oldest 12 s'), '296', '0', '2', btn('Jobs', 'ghost', 'sm')],
                    [mono('reports.daily'), wait('0', '1 later'), '1', '0', '1', btn('Jobs', 'ghost', 'sm')]], sel=1)
    failed = table([('Job', '18%', ''), ('Error', '44%', ''), ('Tries', '12%', ''), ('Failed at', '12%', ''), ('', '14%', 'fl-right')],
                   [[mono('job_8F2K'), f'<span class="r10-ellipsis">zone 6 (Clifton) timed out after 30 s</span>', '5 of 5', muted('11:42'), btn('Retry', 'secondary', 'sm')],
                    [mono('job_8F1W'), f'<span class="r10-ellipsis">zone 6 (Clifton) timed out after 30 s</span>', '5 of 5', muted('11:12'), btn('Retry', 'secondary', 'sm')]])
    sched = table([('Schedule', '24%', ''), ('When', '26%', ''), ('Queues into', '20%', ''), ('Last run', '22%', ''), ('', '8%', 'fl-right')],
                  [[mono('outage-sweep'), 'Every 30 s', mono('outage.check'), f'<span style="color:var(--success)">14:32:00</span> {muted("· 1.1 s")}', f'<button type="button" class="r10-iconbtn" aria-label="Actions">{I("ellipsis", 15)}</button>'],
                   [mono('daily-report'), 'Every day at 06:00 PKT', mono('reports.daily'), f'<span style="color:var(--success)">Today 06:00</span> {muted("· 3.2 s")}', f'<button type="button" class="r10-iconbtn" aria-label="Actions">{I("ellipsis", 15)}</button>'],
                   [mono('weekly-energy'), 'Mondays at 07:00 PKT', mono('reports.daily'), f'<span style="color:var(--success)">15 Dec</span> {muted("· 12.4 s")}', f'<button type="button" class="r10-iconbtn" aria-label="Actions">{I("ellipsis", 15)}</button>'],
                   [mono('dim-sync'), badge('Paused', 'neutral'), mono('schedules.sync'), muted('9 Dec · paused by Ali'), f'<button type="button" class="r10-iconbtn" aria-label="Actions">{I("ellipsis", 15)}</button>']])
    main = (f'{head}{card("Queues", queues, flush=True, end=muted("4 queues"))}'
            f'{card("Failed in outage.check", failed, desc="Each job tried 5 times, waiting longer each time, then stopped.", flush=True, end=f"<span style=display:flex;gap:8px>{btn('Discard', 'ghost', 'sm')}{btn('Retry both', 'secondary', 'sm')}</span>")}'
            f'{card("Schedules", sched, flush=True, end=muted("Times in Asia/Karachi"))}')
    code = ('<pre class="fl-code r10-cmd" style="font-size:12px;line-height:19px">#[job(queue = "outage.check")]\n'
            'async fn check(cx: Cx, zone: i64)\n\n'
            '#[cron("0 6 * * *")]\n'
            'async fn daily_report(cx: Cx)</pre>')
    rail = (rail_section('From your code', code + '<p class="type-caption fl-muted" style="margin:var(--space-2) 0 0">Queues and schedules show up here on the next deploy.</p>') +
            rail_section('Retries', props([('Tries', '5, then failed'), ('Between tries', 'Longer each time'), ('Worker stops', 'Job goes back')])))
    return page_board(t, 'data', 'Queues and schedules', ('Data', 'Queues and schedules'), with_rail(main, rail, 'How jobs run'))


# ================================================================= Watch: Logs
LOG_BARS = [(30, 1, 0), (28, 0, 0), (33, 2, 0), (31, 1, 0), (29, 0, 0), (35, 3, 1), (34, 2, 0), (30, 1, 0), (32, 0, 0), (36, 4, 1), (31, 1, 0), (29, 0, 0),
            (30, 1, 0), (33, 2, 0), (38, 5, 2), (34, 2, 0), (31, 1, 0), (30, 0, 0), (32, 1, 0), (35, 2, 0), (37, 3, 1), (33, 1, 0), (31, 1, 0), (34, 2, 0),
            (36, 2, 0), (32, 1, 0), (30, 0, 0), (31, 1, 0), (35, 3, 1), (33, 2, 0)]


def log_bars():
    n, W, H = len(LOG_BARS), 1000, 64
    bw = W / n
    out = []
    for i, (info, warn, err) in enumerate(LOG_BARS):
        x = i * bw + 3
        tot = info + warn + err
        y = H
        for v, c in ((info, 'color-mix(in oklab, var(--muted-foreground) 32%, transparent)'), (warn, 'var(--warning)'), (err, 'var(--destructive)')):
            h = v / 45 * H
            y -= h
            if h:
                out.append(f'<rect x="{x:.1f}" y="{y:.1f}" width="{bw - 6:.1f}" height="{h:.1f}" fill="{c}" rx="1"/>')
    return (f'<svg class="r10-logbars" viewBox="0 0 {W} {H}" preserveAspectRatio="none" role="img" aria-label="Lines per minute, last hour: 3 errors, 18 warnings">{"".join(out)}</svg>'
            '<div class="r10-logbars__x"><span>13:33</span><span>13:48</span><span>14:03</span><span>14:18</span><span>Now</span></div>')


def board_logs(t):
    head = page_head('Logs', 'Every line from api, dashboard, alerts and your devices. Kept 7 days.',
                     f'<label class="fl-check"><input class="fl-switch" type="checkbox" checked><span class="fl-check__text"><span class="fl-check__label">Live</span></span></label>')
    def lvl(name, n, on=True, tone=''):
        return (f'<button type="button" class="r10-chip{" is-on" if on else ""}" aria-pressed="{"true" if on else "false"}">'
                f'<span class="r10-lvl r10-lvl--{name.lower()}">{name}</span>{f"<span class=fl-faint>{n}</span>" if n else ""}</button>')
    bar = toolbar(search_box('route:/api/zones level:error "timeout"', '340px'), lvl('ERROR', '3'), lvl('WARN', '18'), lvl('INFO', '2,140'), lvl('DEBUG', '', False),
                  select('Source', 'Every source', '150px'), end=segmented('Range', ['15 m', '1 h', '6 h', '24 h', '7 d'], '1 h'))
    rows = [('14:32:08.412', 'INFO', 'api', f'GET /api/zones/4/lights {muted("200 · 18 ms")}'),
            ('14:32:08.120', 'INFO', 'api', f'POST /api/devices/SL-GW-0141/telemetry {muted("202 · 4 ms")}'),
            ('14:32:07.904', 'WARN', 'alerts', f'SMS to Sara Khan retried {muted("· provider answered 429, waiting 2 s")}'),
            ('14:32:06.511', 'ERROR', 'api', 'outage.check failed: zone 6 (Clifton) timed out after 30 s'),
            ('14:32:05.002', 'INFO', 'SL-GW-0141', f'report {muted("mains_v=229 lamps_on=46 rssi_dbm=-63")}'),
            ('14:32:04.880', 'INFO', 'dashboard', f'GET / {muted("200 · 2 ms")}'),
            ('14:32:03.774', 'DEBUG', 'api', f'cache hit {muted("lamp:SL-LT-0418:last")}'),
            ('14:32:01.230', 'WARN', 'floord', f'SL-GW-0117 has not reported for 3 h {muted("· Clifton, Karachi")}'),
            ('14:31:59.018', 'INFO', 'api', f'GET /api/zones {muted("200 · 9 ms")}'),
            ('14:31:58.640', 'INFO', 'SL-GW-0098', f'report {muted("mains_v=226 lamps_on=38 rssi_dbm=-71")}')]
    trs = []
    for i, (ts, lv, src, msg) in enumerate(rows):
        open_ = i == 3
        trs.append(f'<tr class="r10-logrow{" is-open" if open_ else ""}"><td class="r10-logts">{ts}</td><td><span class="r10-lvl r10-lvl--{lv.lower()}">{lv}</span></td>'
                   f'<td class="r10-logsrc">{src}</td><td class="r10-logmsg">{msg}</td></tr>')
        if open_:
            fields = props([('request_id', mono('req_7KQ2M')), ('job', mono('job_8F2K')), ('queue', mono('outage.check')), ('attempt', '5 of 5'),
                            ('took', '30.0 s'), ('deploy', f'{mono("api")} · {mono("4e1c9a2")}')])
            trs.append(f'<tr class="r10-logdetail"><td></td><td colspan="3"><div class="r10-logfields">{fields}'
                       f'<div class="r10-logfields__acts">{btn("Lines from this request", "secondary", "sm", ic="list-filter")}{btn("Open the job", "ghost", "sm", href=t.link("R10-Queues"))}'
                       f'{btn("Ask Floor why", "ghost", "sm", ic="sparkle")}</div></div></td></tr>')
    logtable = (f'<div class="fl-table-wrap"><table class="fl-table r10-logtable" style="width:100%;table-layout:fixed"><thead><tr>'
                f'<th scope="col" style="width:120px"><span>Time</span></th><th scope="col" style="width:76px"><span>Level</span></th>'
                f'<th scope="col" style="width:120px"><span>Source</span></th><th scope="col"><span>Line</span></th></tr></thead><tbody>{"".join(trs)}</tbody></table></div>')
    vol = (f'<div class="fl-card__body" style="padding-bottom:var(--space-3)"><div class="r10-sechead"><h2 class="type-heading">Lines per minute</h2>'
           f'<span class="r10-sechead__end">2,161 lines · 3 errors · 18 warnings</span></div>{log_bars()}</div>')
    main = f'{head}<section class="fl-card fl-card--flush" style="overflow:hidden" aria-label="Logs">{bar}{vol}{logtable}</section>'
    return page_board(t, 'watch', 'Logs', ('Watch', 'Logs'), f'<div class="r10-page"><div class="r10-main">{main}</div></div>')


# ================================================================= Watch: Alerts
def board_alerts(t):
    head = page_head('Alerts', f'What is firing now, and the rules that watch Floor’s numbers. Device rules live in <a class="r10-link" href="{t.link("R10-Rules")}">Rules</a>.',
                     btn('New alert rule', 'primary', ic='plus'))
    stats = strip([('Firing now', '2', '', '1 critical · 1 warning', 'danger', None), ('Pending', '1', '', 'Fires if it holds 10 min', '', None),
                   ('Resolved today', '5', '', 'Longest 42 min', '', None), ('Silenced', '0', '', 'Nothing muted', '', None)], n=4)
    def firing(sev, tone, title, sub, since, acts):
        return (f'<div class="r10-alert"><span class="r10-alert__bar" style="background:var(--{tone})"></span>'
                f'<div class="r10-alert__text"><div class="r10-alert__title">{badge(sev, "danger" if tone == "destructive" else tone)}<b>{title}</b></div>'
                f'<span class="r10-alert__sub">{sub}</span></div><span class="r10-alert__since">{since}</span><div class="r10-actions">{acts}</div></div>')
    fire = (firing('Critical', 'destructive', '9 devices offline in Clifton', f'Rule {mono("zone-offline")} · SL-GW-0117 and 8 lamps behind it · SMS sent to Ali',
                   'Since 11:24', f'{btn("Silence 1 h", "ghost", "sm")}{btn("Acknowledge", "secondary", "sm")}') +
            firing('Warning', 'warning', 'SL-LT-0418 is dark', f'Rule {mono("lamp-dark")} · Model Town · 0 W while it should be on', 'For 2 days',
                   f'{btn("Silence 1 h", "ghost", "sm")}{btn("Acknowledge", "secondary", "sm")}') +
            f'<div class="r10-alert is-pending"><span class="r10-alert__bar" style="background:var(--faint)"></span>'
            f'<div class="r10-alert__text"><div class="r10-alert__title">{badge("Pending", "neutral")}<b>MQTT is dropping messages</b></div>'
            f'<span class="r10-alert__sub">{mono("increase(floor_mqtt_dropped_total[10m]) > 0")} · true for 3 of 10 min</span></div><span class="r10-alert__since">14:29</span><div class="r10-actions"></div></div>')
    def sw(on=True):
        return f'<input class="fl-switch" type="checkbox"{" checked" if on else ""} aria-label="On">'
    rules = table([('Rule', '22%', ''), ('Condition', '40%', ''), ('Severity', '12%', ''), ('Notify', '16%', ''), ('On', '10%', 'fl-right')],
                  [[cell2('MQTT dropping', 'for 10 min'), f'<span class="r10-ellipsis">{mono("increase(floor_mqtt_dropped_total[10m]) > 0")}</span>', badge('Warning', 'warning'), 'Ops', sw()],
                   [cell2('api errors', 'for 5 min'), f'<span class="r10-ellipsis">{mono("rate(floor_http_requests_total{status=~\"5..\"}[5m]) > 0.5")}</span>', badge('Critical', 'danger'), 'Ops, webhook', sw()],
                   [cell2('Backup missed', 'at once'), f'<span class="r10-ellipsis">{mono("time() - floor_backup_last_success_timestamp_seconds > 93600")}</span>', badge('Critical', 'danger'), 'Ops', sw()],
                   [cell2('Engine dropping', 'for 5 min'), f'<span class="r10-ellipsis">{mono("increase(floor_engine_triggers_total{result=\"dropped\"}[5m]) > 0")}</span>', badge('Warning', 'warning'), 'Ops', sw(False)]])
    main = (f'{head}{stats}<section class="fl-card fl-card--flush" style="overflow:hidden" aria-labelledby="h-firing"><div class="fl-card__header"><div><h2 class="fl-card__title" id="h-firing">Firing now</h2></div></div>{fire}</section>'
            f'{card("Alert rules", rules, desc="PromQL over Floor’s metrics for this project.", flush=True, end=muted("4 rules"))}')
    ops = ''.join(f'<div class="r10-person"><span class="fl-avatar fl-avatar--sm">{a}</span><span class="r10-vhist__body"><span>{n}</span><span class="r10-vhist__when">{w}</span></span></div>'
                  for a, n, w in [('A', 'Ali', 'Email and SMS, critical only by SMS'), ('SK', 'Sara Khan', 'Email')])
    hooks = props([('Endpoints', '2 webhooks'), ('When it fires', mono('alert.fired')), ('When it ends', mono('alert.resolved'))])
    done = ''.join(f'<li><i style="--c:var(--success)"></i><div class="r10-events__text"><b>{a}</b><span>{b}</span></div></li>' for a, b in
                   [('api errors', '09:12 to 09:54 · after deploy 4e1c9a2'), ('SL-LT-0233 dark', '06:02 to 06:20'), ('MQTT dropping', '03:10 to 03:14')])
    rail = (rail_section('Who gets alerts', f'<div style="display:grid;gap:12px">{ops}</div>', f'<a class="r10-link type-caption" href="#">Edit</a>') +
            rail_section('Project webhooks', hooks) + rail_section('Resolved today', f'<ul class="r10-events">{done}</ul>'))
    return page_board(t, 'watch', 'Alerts', ('Watch', 'Alerts'), with_rail(main, rail, 'Alert routing'))


# ================================================================= Watch: Rules, and one rule
RULE_TOML = '''<span class="t-key">name</span>        = <span class="t-str">"lamp-dark"</span>
<span class="t-key">severity</span>    = <span class="t-str">"warning"</span>
<span class="t-key">description</span> = <span class="t-str">"Lamp is dark"</span>

<span class="t-sec">[trigger]</span>
<span class="t-key">telemetry</span>   = <span class="t-str">"watts"</span>
<span class="t-key">device_type</span> = <span class="t-str">"sl-lamp"</span>

<span class="t-sec">[condition]</span>
<span class="t-key">when</span>    = <span class="t-str">"watts &lt; 5"</span>
<span class="t-key">for</span>     = <span class="t-str">"10m"</span>
<span class="t-key">only_if</span> = <span class="t-str">"lamp_on"</span>

<span class="t-sec">[group]</span>
<span class="t-key">by</span>          = <span class="t-str">"device_id"</span>
<span class="t-key">clear_after</span> = <span class="t-str">"5m"</span>

<span class="t-sec">[[action]]</span>
<span class="t-key">type</span>  = <span class="t-str">"open_alert"</span>
<span class="t-key">title</span> = <span class="t-str">"{device} is dark"</span>

<span class="t-sec">[[action]]</span>
<span class="t-key">type</span>    = <span class="t-str">"notify"</span>
<span class="t-key">channel</span> = <span class="t-str">"sms"</span>
<span class="t-key">to</span>      = <span class="t-str">"user:sara"</span>

<span class="t-sec">[[action]]</span>
<span class="t-key">type</span> = <span class="t-str">"webhook"</span>'''


def board_rules(t):
    head = page_head('Rules', 'Rules watch device telemetry and geofences. When one holds, Floor opens an alert, tells someone, or calls your webhooks.',
                     btn('New rule', 'primary', ic='plus'))
    def now(n):
        return badge(f'{n} firing', 'danger' if n > 2 else 'warning') if n else muted('Quiet')
    rows = [[cell2(mono('zone-offline'), 'Critical', href=None), f'{mono("sl-gateway")}, {mono("sl-lamp")} · no report for 10 min', now(9), '4', muted('09:40')],
            [f'<div class="fl-cell__stack"><a class="fl-cell__title r10-cell-link" href="{t.link("R10-Rule")}">{mono("lamp-dark")}</a><span class="fl-cell__meta">Warning</span></div>',
             f'{mono("sl-lamp")} · {mono("watts")} under 5 W for 10 min, while on', now(1), '12', muted('2 Dec')],
            [cell2(mono('mains-weak'), 'Warning'), f'{mono("sl-gateway")} · {mono("mains_v")} under 190 V for 5 min', now(0), '3', muted('28 Nov')],
            [cell2(mono('cabinet-door'), 'Warning'), f'{mono("sl-gateway")} · {mono("door")} open 2 min, 22:00 to 06:00', now(0), '1', muted('12 Oct')],
            [cell2(mono('gateway-moved'), 'Critical'), f'{mono("sl-gateway")} · leaves its zone', now(0), '0', muted('12 Oct')]]
    rules = table([('Rule', '19%', ''), ('Watches', '40%', ''), ('Now', '13%', ''), ('Fired in 30 d', '14%', 'fl-right'), ('Changed', '14%', 'fl-right')], rows, sel=1)
    fences = props([('Mall Road', '58 devices'), ('Gulberg III', '61 devices'), ('Model Town', '52 devices'), ('DHA Phase 5', '49 devices'), ('Johar Town', '47 devices'), ('Clifton', '45 devices')])
    main = f'{head}{card("Device rules", rules, flush=True, end=muted("5 rules"))}'
    rail = (rail_section('Geofences', fences + f'<div style="margin-top:var(--space-3)">{btn("Draw on the map", "secondary", "sm", ic="map", href=t.link("R10-Map"))}</div>') +
            rail_section('How rules run', '<p class="type-caption fl-muted" style="margin:0">Floor checks each report as it arrives, and reloads rules within 30 s of a change. One alert per device, cleared after the condition stops for the time you set.</p>'))
    return page_board(t, 'watch', 'Rules', ('Watch', 'Rules'), with_rail(main, rail, 'Geofences'))


def board_rule(t):
    acts = (f'<label class="fl-check"><input class="fl-switch" type="checkbox" checked><span class="fl-check__text"><span class="fl-check__label">On</span></span></label>'
            f'{btn("Edit", "secondary", ic="pencil")}')
    head = page_head(mono('lamp-dark'), 'A lamp draws no power while it should be on. Opens a warning, texts Sara Khan and calls your webhooks.', acts,
                     after_title=' ' + badge('1 firing', 'warning'))
    def node(kind, icon, title, sub, sel=False):
        return (f'<div class="r10-node{" is-sel" if sel else ""}"><span class="r10-node__kind">{I(icon, 13)}{kind}</span>'
                f'<b class="r10-node__title">{title}</b><span class="r10-node__sub">{sub}</span></div>')
    flow = (f'<div class="r10-flow" role="img" aria-label="When an sl-lamp reports watts under 5 for 10 minutes while on, open an alert, notify Sara Khan by SMS and call webhooks">'
            f'<div class="r10-flow__col">{node("Starts when", "activity", f"{mono('watts')} arrives", f"from any {mono('sl-lamp')}")}</div>'
            f'<span class="r10-flow__edge" aria-hidden="true"></span>'
            f'<div class="r10-flow__col">{node("Holds when", "filter", "Under 5 W for 10 min", f"only while {mono('lamp_on')} is true", sel=True)}</div>'
            f'<span class="r10-flow__edge" aria-hidden="true"></span>'
            f'<div class="r10-flow__col r10-flow__col--acts">{node("Then", "triangle-alert", "Open a warning", "“{device} is dark”")}'
            f'{node("Then", "message-square", "Text Sara Khan", "SMS")}{node("Then", "webhook", "Call webhooks", mono("rule.fired"))}</div></div>')
    flow_card = card('Flow', flow, end=muted('Clears 5 min after it stops holding'))
    firing = table([('Device', '24%', ''), ('Zone', '20%', ''), ('Value', '14%', 'fl-right'), ('Since', '20%', ''), ('Done', '22%', '')],
                   [[f'<span class="r10-devcell">{state_icon("offline")}{mono("SL-LT-0418")}</span>', 'Model Town', '0 W', muted('15 Dec 18:12'), muted('Alert · SMS · webhook')]])
    test = (f'<div class="r10-test"><div class="r10-test__head">{segmented("Replay", ["24 h", "7 d", "30 d"], "7 d")}'
            f'<span class="fl-muted type-caption">Replayed 596,736 readings from 296 lamps</span></div>'
            f'<p class="r10-test__res"><b>Would have fired 3 times</b> on 2 lamps. SL-LT-0418 twice, SL-LT-0233 once.</p></div>')
    main = (f'{head}{flow_card}{card("Firing now", firing, flush=True, end=btn("Open in Alerts", "ghost", "sm", href=t.link("R10-Alerts")))}'
            f'{card("Test against real readings", test, end=btn("Run again", "secondary", "sm", ic="play"))}')
    file_ = (f'<section class="fl-terminal r10-file" aria-label="rules/lamp-dark.toml"><div class="fl-terminal__bar"><strong>rules/lamp-dark.toml</strong>'
             f'<span class="r10-term__tools"><button type="button" class="r10-iconbtn" aria-label="Copy">{I("copy", 14)}</button></span></div>'
             f'<pre class="fl-terminal__screen r10-typefile">{RULE_TOML}</pre></section>')
    hist = ''.join(f'<li><span class="r10-vhist__v">v{v}</span><span class="r10-vhist__body"><span>{w}</span><span class="r10-vhist__when">{when}</span></span></li>' for v, when, w in
                   [('3', '2 Dec · Ali', 'Only while lamp_on'), ('2', '20 Nov · Sara Khan', 'SMS to Sara'), ('1', '12 Oct · Ali', 'First version')])
    rail = rail_section('Rule file', file_) + rail_section('History', f'<ol class="r10-vhist">{hist}</ol>')
    return page_board(t, 'watch', 'Rules', ('Watch', 'Rules', 'lamp-dark'), with_rail(main, rail, 'Rule file'))


# ================================================================= Auth: the product's people
AUTH_PEOPLE = [('SK', 'Sara Khan', 'sara@lights.yarrel.com', 'Admin', 'Gulberg Residency', 'Email code', 'Active', '12 min ago'),
               ('BA', 'Bilal Ahmed', '+92 300 ••• 4411', 'Technician', 'Gulberg Residency', 'Phone code', 'Active', '1 h ago'),
               ('AM', 'Ayesha Malik', 'ayesha@modeltown.pk', 'Admin', 'Model Town Society', 'Email and password', 'Active', 'Yesterday'),
               ('UT', 'Usman Tariq', '+92 321 ••• 0937', 'Technician', 'Clifton Works', 'Phone code', 'Active', '3 days ago'),
               ('KS', 'Kamran Shah', 'pole-crew-7', 'Technician', 'Clifton Works', 'Username', 'Active', '3 days ago'),
               ('HR', 'Hina Raza', 'hina@modeltown.pk', 'Viewer', 'Model Town Society', 'Email code', 'Invited', muted('Not yet')),
               ('ZI', 'Zain Iqbal', 'zain@gulbergresidency.pk', 'Viewer', 'Gulberg Residency', 'Email code', 'Disabled', '2 Nov')]


def props_stack(rows):
    return '<dl class="r10-props r10-props--stack">' + ''.join(f'<div class="r10-prop"><dt>{k}</dt><dd>{v}</dd></div>' for k, v in rows) + '</dl>'


def person_cell(av, name, sub):
    return (f'<span class="r10-person"><span class="fl-avatar fl-avatar--sm">{av}</span><span class="r10-vhist__body"><span>{name}</span>'
            f'<span class="r10-vhist__when">{sub}</span></span></span>')


def board_users(t):
    head = page_head('Users', 'People who sign in to Street Lights’ dashboard and apps. Not your Floor team.',
                     f'{btn("Export", "secondary", ic="download")}{btn("Add a person", "primary", ic="user-plus")}')
    stats = strip([('Users', '1,284', '', 'In 6 organizations', '', None), ('Signed in this week', '412', '', '32% of everyone', '', None),
                   ('Invited, not joined', '7', '', 'Oldest 9 days', '', None), ('Failed sign-ins today', '3', '', 'No lockouts', '', None)], n=4)
    bar = toolbar(search_box('Search by name, email, phone or username', '320px'), select('Status', 'Every status', '140px'),
                  select('Organization', 'Every organization', '190px'), end=muted('1,284 people'))
    tone = {'Active': 'success', 'Invited': 'info', 'Disabled': 'neutral'}
    rows = [[person_cell(a, n, s), r, o, m, badge(st, tone[st]), muted(l) if isinstance(l, str) and '<' not in l else l,
             f'<button type="button" class="r10-iconbtn" aria-label="Actions for {n}">{I("ellipsis", 15)}</button>'] for a, n, s, r, o, m, st, l in AUTH_PEOPLE]
    users = table([('Person', '27%', ''), ('Role', '11%', ''), ('Organization', '17%', ''), ('Signs in with', '15%', ''), ('Status', '10%', ''), ('Last sign-in', '13%', ''), ('', '7%', 'fl-right')], rows)
    main = f'{head}{stats}<section class="fl-card fl-card--flush" style="overflow:hidden" aria-label="People">{bar}{users}{pager("7 of 1,284, newest sign-in first", 1284)}</section>'
    return page_board(t, 'auth', 'Users', ('Auth', 'Users'), f'<div class="r10-page"><div class="r10-main">{main}</div></div>')


def board_orgs(t):
    head = page_head('Organizations', 'The groups your customers belong to. Each person has a role in each organization they join.',
                     btn('New organization', 'primary', ic='plus'))
    stats = strip([('Organizations', '6', '', '2 made this month', '', None), ('Memberships', '1,302', '', '18 people are in two', '', None),
                   ('Pending invitations', '14', '', 'Expire after 7 days', '', None), ('Verified domains', '3', '', 'People join on their own', '', None)], n=4)
    def org(name, slug):
        return cell2(name, mono(slug))
    rows = [[org('Gulberg Residency', 'gulberg-residency'), '412', '3', f'{mono("gulbergresidency.pk")} {badge("Auto-invite", "success")}', muted('12 Oct')],
            [org('Model Town Society', 'model-town'), '380', '2', f'{mono("modeltown.pk")} {badge("Auto-invite", "success")}', muted('14 Oct')],
            [org('Clifton Works', 'clifton-works'), '214', '2', f'{mono("cliftonworks.pk")} {badge("Unverified", "warning")}', muted('2 Nov')],
            [org('DHA Phase 5 Residents', 'dha-5'), '188', '1', muted('None'), muted('20 Nov')],
            [org('Johar Town Traders', 'johar-town'), '96', '1', muted('None'), muted('3 Dec')],
            [org('Yarrel staff', 'yarrel'), '12', '3', f'{mono("yarrel.com")} {badge("Auto-invite", "success")}', muted('12 Oct')]]
    orgs = table([('Organization', '30%', ''), ('Members', '12%', 'fl-right'), ('Admins', '10%', 'fl-right'), ('Domain', '34%', ''), ('Created', '14%', 'fl-right')], rows)
    bar = toolbar(search_box('Search by name, slug or domain', '300px'), end=select('Sort', 'Most members first', '190px'))
    main = f'{head}{stats}<section class="fl-card fl-card--flush" style="overflow:hidden" aria-label="Organizations">{bar}{orgs}</section>'
    roles = props([('Admin', '12 people'), ('Technician', '208 people'), ('Viewer', '1,082 people')])
    act = ''.join(f'<li><i style="--c:{c}"></i><div class="r10-events__text"><b>{a}</b><span>{b}</span></div></li>' for c, a, b in
                  [('var(--success)', 'Hina Raza was invited', 'Model Town Society · by Ayesha Malik · 2 h ago'),
                   ('var(--success)', '4 people joined by domain', 'Gulberg Residency · today'),
                   ('var(--faint)', 'Zain Iqbal left', 'Gulberg Residency · 2 Nov')])
    rail = (rail_section('Roles in use', roles, f'<a class="r10-link type-caption" href="{t.link("R10-Roles")}">Edit roles</a>') +
            rail_section('Recent activity', f'<ul class="r10-events">{act}</ul>'))
    return page_board(t, 'auth', 'Organizations', ('Auth', 'Organizations'), with_rail(main, rail, 'Roles and activity'))


def board_roles(t):
    head = page_head('Roles and permissions', 'What each role may do. Your backend checks them; Floor puts the role in every token.',
                     f'{btn("New feature", "secondary", ic="plus")}{btn("New role", "primary", ic="plus")}')
    roles = [('Admin', 'admin', '12'), ('Technician', 'technician', '208'), ('Viewer', 'viewer', '1,082')]
    perms = [('devices', [('read', (1, 1, 1)), ('command', (1, 1, 0)), ('configure', (1, 0, 0))]),
             ('schedules', [('read', (1, 1, 1)), ('edit', (1, 1, 0))]),
             ('alerts', [('read', (1, 1, 1)), ('acknowledge', (1, 1, 0))]),
             ('reports', [('read', (1, 1, 1)), ('export', (1, 0, 0))]),
             ('members', [('invite', (1, 0, 0)), ('remove', (1, 0, 0))])]
    th = ''.join(f'<th scope="col" class="r10-matrix__role"><span>{n}</span><span class="r10-matrix__sub">{mono(k)} · {c}</span></th>' for n, k, c in roles)
    body = []
    for feat, acts in perms:
        body.append(f'<tr class="r10-matrix__feat"><th scope="rowgroup" colspan="4">{mono(feat)}</th></tr>')
        for a, on in acts:
            cells = ''.join(f'<td class="r10-matrix__cell"><input class="fl-checkbox" type="checkbox"{" checked" if v else ""}{" disabled" if i == 0 else ""} aria-label="{roles[i][0]} may {a} {feat}"></td>' for i, v in enumerate(on))
            body.append(f'<tr><th scope="row" class="r10-matrix__act">{mono(f"{feat}.{a}")}</th>{cells}</tr>')
    matrix = (f'<div class="fl-table-wrap"><table class="fl-table r10-matrix" style="width:100%;table-layout:fixed"><thead><tr><th scope="col" style="width:34%"><span>Permission</span></th>{th}</tr></thead>'
              f'<tbody>{"".join(body)}</tbody></table></div>')
    main = f'{head}{card("Permissions", matrix, desc="Admin holds every permission. Changes apply from each person’s next token, within the hour.", flush=True, end=muted("5 features · 11 actions"))}'
    code = ('<pre class="fl-code r10-cmd" style="font-size:11.5px;line-height:18px">// 403 unless their role may\ncx.require("devices", "command")?\n\n'
            'if cx.can("reports", "export") {\n    // show the button\n}</pre>')
    rail = (rail_section('Who gets which role', props([('Creator role', 'Admin'), ('Default role', 'Viewer'), ('In tokens as', mono('org_role'))])) +
            rail_section('Check it in your backend', code + '<p class="type-caption fl-muted" style="margin:var(--space-2) 0 0">Both read the signed-in person’s role in the organization they are using.</p>') +
            rail_section('Floor permissions', '<p class="type-caption fl-muted" style="margin:0">Who on your Floor team may change these is set in Settings, Sign-in and access.</p>'))
    return page_board(t, 'auth', 'Roles and permissions', ('Auth', 'Roles and permissions'), with_rail(main, rail, 'How roles are used'))


def method_row(icon, title, desc, on=True, extra=''):
    sw = f'<input class="fl-switch" type="checkbox"{" checked" if on else ""} aria-label="{title}">'
    mark = logo_tile(icon) if icon in BRANDS else f'<span class="r10-method__icon">{I(icon, 16)}</span>'
    return (f'<div class="r10-method{" is-off" if not on else ""}"><span class="r10-method__mark">{mark}</span><div class="r10-method__text"><b>{title}</b>'
            f'<span>{desc}</span>{f"<div class=r10-method__opts>{extra}</div>" if extra else ""}</div>{sw}</div>')


def board_methods(t):
    head = page_head('Sign-in methods', 'How people prove who they are. Turn on as many as you like; each person uses the ones their account has.', '')
    pw = (method_row('mail', 'Email and password', 'An email address and a password. Floor stores only a hash.', True,
                     f'<span class="r10-opt"><span>Confirm the email first</span>{select("Confirm", "Yes, with a link", "170px")}</span>'
                     f'<span class="r10-opt"><span>Shortest password</span>{select("Length", "10 characters", "150px")}</span>') +
          method_row('at-sign', 'Username and password', 'For a shared device, like a crew tablet, where nobody has their own email.', True))
    code = (method_row('mail-check', 'Email code', 'A 6-digit code, or a link to tap, sent to their email. No password to remember.', True,
                       f'<span class="r10-opt"><span>Send</span>{segmented("Send", ["A code", "A link", "Both"], "Both")}</span>') +
            method_row('smartphone', 'Phone code', 'A 6-digit code to their phone number, sent with your SMS provider.', True,
                       f'<span class="r10-opt"><span>Sent with</span><span class="r10-brandrow">{brand_cell("twilio", "Twilio")}<span class="fl-muted">with</span>{brand_cell("vonage", "Vonage")}<span class="fl-muted">as backup</span></span></span>'))
    def keys(app, cid):
        return (f'<span class="r10-opt"><span>Keys</span>{select("Keys", app, "190px")}</span>'
                f'<span class="r10-opt"><span>Client ID</span><span class="fl-mono r10-opt__val">{cid}</span></span>')
    other = (method_row('google', 'Google', 'Any Google account, including Google Workspace. 412 sign-ins in the last 30 days.', True,
                        keys('Your own Google app', '284013…-sl.apps.googleusercontent.com')) +
             method_row('microsoft', 'Microsoft', 'Work and school accounts from Microsoft Entra ID. 96 sign-ins in the last 30 days.', True,
                        keys('Your own Entra app', '6f1c…-9a2e') + f'<span class="r10-opt"><span>Accounts</span>{select("Accounts", "Work or school only", "190px")}</span>') +
             method_row('apple', 'Apple', 'Sign in with Apple. People can hide their real email behind an Apple relay address.', False) +
             method_row('github', 'GitHub', 'Best for developer tools.', False))
    other += ('<p class="r10-cardnote">When the email matches someone who already has an account, Floor links the two only if the provider '
              'has verified that email. Otherwise it asks them to sign in the usual way first.</p>')
    main = (f'{head}{card("With a password", pw, flush=True)}'
            f'{card("With a one-time code", code, desc="Codes last 10 minutes and allow 5 tries.", flush=True)}{card("With another account", other, desc="A button that signs people in with an account they already have.", flush=True)}')
    preview = (f'<div class="r10-signin" aria-label="Preview of the sign-in screen"><div class="r10-signin__brand"><span class="r10-signin__logo">SL</span>Street Lights</div>'
               f'<b class="r10-signin__title">Sign in</b>'
               f'<span class="r10-signin__btn is-ghost is-brand">{logo("google", 15)}Continue with Google</span>'
               f'<span class="r10-signin__btn is-ghost is-brand">{logo("microsoft", 14)}Continue with Microsoft</span>'
               f'<span class="r10-signin__or">or</span><span class="r10-signin__label">Email or username</span><div class="fl-input r10-signin__input">sara@lights.yarrel.com</div>'
               f'<span class="r10-signin__btn">Email me a code</span><span class="r10-signin__or">or</span><span class="r10-signin__btn is-ghost">Use my password</span>'
               f'<span class="r10-signin__btn is-ghost">Use my phone</span></div>')
    cb = '<pre class="fl-code r10-cmd" style="font-size:11.5px;line-height:18px">https://app.usefloor.dev\n  /auth/v1/sl/callback/google</pre>'
    rail = (rail_section('What people see', preview + '<p class="type-caption fl-muted" style="margin:var(--space-2) 0 0">Your app shows this with createAuth, or builds its own.</p>') +
            rail_section('Setting up a provider', '<p class="type-caption fl-muted" style="margin:0 0 var(--space-2)">Make an app at the provider and paste this as its redirect URL. Floor shows the one for each provider when you set it up.</p>' + cb))
    return page_board(t, 'auth', 'Sign-in methods', ('Auth', 'Sign-in methods'), with_rail(main, rail, 'Sign-in preview'))


def board_signups(t):
    head = page_head('Sign-ups and sessions', 'Who may make an account, how long they stay signed in, and what stops guessing.', '')
    def opt(title, desc, on=False, extra=''):
        return (f'<label class="r10-radio{" is-on" if on else ""}"><input type="radio" name="who"{" checked" if on else ""}><span class="r10-radio__text"><b>{title}</b>'
                f'<span>{desc}</span>{extra}</span></label>')
    doms = '<div class="r10-radio__extra"><span class="fl-input fl-input--mono" style="display:block">gulbergresidency.pk, modeltown.pk, yarrel.com</span></div>'
    who = (f'<div class="r10-radios">{opt("Invited people only", "An admin of an organization invites them.")}'
           f'{opt("Anyone at these domains", "People with a work email at a verified domain join that organization.", True, doms)}'
           f'{opt("Anyone", "Open sign-up. They join no organization until invited.")}</div>')
    sess = (setting('Stay signed in for', 'Refreshed while they use it.', select('Session', '30 days', '150px')) +
            setting('Sign out when idle', 'For shared tablets in the crew vans.', select('Idle', '8 hours', '150px')) +
            setting('One session at a time', 'Signing in somewhere new signs them out elsewhere.', '<input class="fl-switch" type="checkbox" aria-label="One session at a time">'))
    guard = (setting('Lock after failed tries', 'Locks that sign-in, not the whole account.', select('Tries', '5 tries for 15 min', '190px')) +
             setting('Slow down repeat codes', 'Wait 30 s between codes to one address or phone.', '<input class="fl-switch" type="checkbox" checked aria-label="Slow down repeat codes">'))
    main = (f'{head}{card("Who can make an account", who)}{card("Sessions", sess, flush=True)}{card("Guard against guessing", guard, flush=True)}')
    now = props([('Signed in now', '418 sessions'), ('On phones', '61%'), ('Locked today', '0')])
    danger = (f'<p class="type-caption fl-muted" style="margin:0 0 10px">Every token stops working within a minute. People sign in again.</p>'
              f'{btn("Sign everyone out", "danger-outline", "sm")}')
    rail = (rail_section('Right now', now) +
            rail_section('What the backend checks', '<p class="type-caption fl-muted" style="margin:0">cx.user() checks the token’s signature and expiry on every call. Nothing to set up.</p>') +
            rail_section('Danger zone', danger))
    return page_board(t, 'auth', 'Sign-ups and sessions', ('Auth', 'Sign-ups and sessions'), with_rail(main, rail, 'Sessions now'))


def board_authmsgs(t):
    head = page_head('Messages', 'What Floor sends when someone signs in, confirms an email, resets a password or is invited. Only methods that are on appear.', '')
    rows = [('mail-check', 'Email code', mono('auth_email_code'), 'The product’s own', True),
            ('smartphone', 'Phone code', mono('auth_phone_code'), 'Floor’s wording', False),
            ('mail', 'Confirm your email', mono('auth_confirm'), 'Floor’s wording', False),
            ('key-round', 'Reset password', mono('auth_reset'), 'Floor’s wording', False),
            ('user-plus', 'Invite', mono('auth_invite'), 'The product’s own', False)]
    items = []
    for ic, title, name, who, open_ in rows:
        items.append(f'<div class="r10-msgrow{" is-open" if open_ else ""}"><span class="r10-method__icon">{I(ic, 16)}</span><div class="r10-method__text"><b>{title}</b><span>{name}</span></div>'
                     f'{badge(who, "success" if who.startswith("The") else "neutral")}{I("chevron-down" if open_ else "chevron-right", 15, style="color:var(--faint)")}</div>')
        if open_:
            items.append(f'<div class="r10-msgedit"><div class="r10-msgedit__form">'
                         f'{field("Subject", "<span class=fl-input style=display:block>Your Street Lights code: {{code}}</span>")}'
                         f'<div class="r10-msgedit__langs">{segmented("Language", ["English", "اردو"], "English")}<span class="fl-faint type-caption">Urdu is optional; Floor sends it when their device asks for Urdu.</span></div>'
                         f'<span class="fl-textarea r10-msgedit__body">Hello {{{{name}}}},\n\n{{{{code}}}} is your Street Lights code. It works for 10 minutes.\n\nIf you didn’t ask for it, you can ignore this email.\n\nStreet Lights · Yarrel</span>'
                         f'<div class="r10-msgedit__fills">Fills in {mono("{{name}}")} {mono("{{code}}")} {mono("{{link}}")} {mono("{{product}}")}</div>'
                         f'<div class="r10-actions">{btn("Go back to Floor’s wording", "ghost", "sm")}{btn("Save", "primary", "sm")}</div></div>'
                         f'<div class="r10-mail" aria-label="Preview"><div class="r10-mail__head"><b>Street Lights</b><span>to sara@lights.yarrel.com</span></div>'
                         f'<div class="r10-mail__subj">Your Street Lights code: 481 207</div><div class="r10-mail__code">481 207</div>'
                         f'<p>Hello Sara,</p><p>481 207 is your Street Lights code. It works for 10 minutes.</p></div></div>')
    main = f'{head}<section class="fl-card fl-card--flush" style="overflow:hidden" aria-label="Sign-in messages">{"".join(items)}</section>'
    rail = (rail_section('Sent from', props_stack([('Email', mono('no-reply@lights.yarrel.com')), ('SMS', 'Twilio, with Vonage as backup'), ('Domain', f'{mono("lights.yarrel.com")} {badge("Verified", "success")}')])) +
            rail_section('Last 24 hours', props([('Codes sent', '1,904'), ('Delivered', '99.2%'), ('Used', '88%')])))
    return page_board(t, 'auth', 'Messages', ('Auth', 'Messages'), with_rail(main, rail, 'Sending'))


def board_keys(t):
    head = page_head('Keys and URLs', 'What your apps need to sign people in, and where Floor may send them back to.', '')
    def copy_row(label, value, note=''):
        return (f'<div class="r10-keyrow"><span class="r10-keyrow__label">{label}</span><span class="r10-keyrow__val">{mono(value)}'
                f'<button type="button" class="r10-iconbtn" aria-label="Copy {label}">{I("copy", 14)}</button></span>'
                f'{f"<span class=r10-keyrow__note>{note}</span>" if note else ""}</div>')
    apps = (copy_row('Auth URL', 'https://app.usefloor.dev/auth/v1/sl') +
            copy_row('Publishable key', 'pk_sl_9fk2m7qv4tx8wz1rbn5c3hd6aj', 'Safe in a browser or a phone app: it names the project and opens nothing by itself.'))
    setup = ('<pre class="fl-code r10-cmd" style="font-size:12px;line-height:19px">import { createAuth } from \'@usefloor/floor\'\n'
             'const auth = createAuth({\n  url: \'https://app.usefloor.dev\',\n  project: \'sl\',\n  key: \'pk_sl_9fk2m7qv4tx8wz1rbn5c3hd6aj\',\n})'
             f'<button type="button" class="fl-code__copy" aria-label="Copy the client setup">{I("copy", 14)}</button></pre>')
    urls = table([('URL', '56%', ''), ('For', '30%', ''), ('', '14%', 'fl-right')],
                 [[mono('https://lights.yarrel.com/*'), 'The dashboard', f'<button type="button" class="r10-iconbtn" aria-label="Remove">{I("x", 14)}</button>'],
                  [mono('streetlights://auth'), 'The crew app', f'<button type="button" class="r10-iconbtn" aria-label="Remove">{I("x", 14)}</button>'],
                  [mono('http://localhost:5173/*'), 'Local development', f'<button type="button" class="r10-iconbtn" aria-label="Remove">{I("x", 14)}</button>']])
    main = (f'{head}{card("For the apps", apps + setup, end=btn("Roll the publishable key", "ghost", "sm", ic="rotate-ccw"))}'
            f'{card("Where people may be sent back to", urls, desc="Links in emails and sign-in redirects go only to these. A * matches any path.", flush=True, end=btn("Add a URL", "secondary", "sm", ic="plus"))}'
            f'{card("For servers", "<p style=margin:0;font-size:14px;color:var(--foreground)>Street Lights’ backend needs no key: cx.user() checks every token itself. Anything else that must check one can use the signing keys at <span class=fl-mono style=font-size:13px>https://app.usefloor.dev/auth/v1/sl/.well-known/jwks.json</span>.</p>")}')
    rail = (rail_section('Key history', props([('Made', '12 Oct · Ali'), ('Rolled', 'Never')])) +
            rail_section('Used by', props_stack([('The dashboard', mono('lights.yarrel.com')), ('The crew app', 'Android 2.3, iOS 2.3')])) +
            rail_section('Rolling the key', '<p class="type-caption fl-muted" style="margin:0">Old apps keep working for 24 hours, so ship the new key first.</p>'))
    return page_board(t, 'auth', 'Keys and URLs', ('Auth', 'Keys and URLs'), with_rail(main, rail, 'App setup'))


# ================================================================= Messages: providers, templates, log, email domains, webhooks
def board_providers(t):
    head = page_head('Providers', 'The services Street Lights’ email, SMS, WhatsApp and push go out through. If the main one can’t be reached, Floor tries the backup.',
                     btn('Add a provider', 'primary', ic='plus'))
    def prow(icon, name, role, status, stat, note=''):
        tone = 'success' if role == 'Main' else 'neutral'
        st = {'Healthy': ('success', 'Healthy'), 'Idle': ('neutral', 'Idle'), 'Failing': ('danger', 'Failing'), 'Connected': ('success', 'Connected'), 'Flagged': ('warning', 'Flagged by Meta')}[status]
        return [f'<span class="r10-person">{logo_tile(icon) if icon in BRANDS else f"<span class=r10-method__icon>{I(icon, 16)}</span>"}<span class="r10-vhist__body"><span>{name}</span><span class="r10-vhist__when">{note}</span></span></span>',
                badge(role, tone), muted(stat), badge(st[1], st[0]),
                f'<span class="r10-actions" style="justify-content:flex-end">{btn("Send a test", "ghost", "sm")}<button type="button" class="r10-iconbtn" aria-label="Actions for {name}">{I("ellipsis", 15)}</button></span>']
    heads = [('Provider', '31%', ''), ('Role', '10%', ''), ('Today', '24%', ''), ('Status', '17%', ''), ('', '18%', 'fl-right')]
    email = table(heads, [prow('resend', 'Resend', 'Main', 'Healthy', '1,412 sent · 99.6% delivered', f'From {mono("lights.yarrel.com")}'),
                          prow('aws', 'Amazon SES', 'Backup', 'Idle', '0 sent', 'eu-west-1')])
    sms = table(heads, [prow('twilio', 'Twilio', 'Main', 'Healthy', '402 sent · 98.1% delivered', 'Sender ID STLIGHTS'),
                        prow('vonage', 'Vonage', 'Backup', 'Healthy', '18 sent · took over 14:31', 'When Twilio answers 429')])
    wa = table(heads, [prow('whatsapp', '+92 42 3577 0141', 'Main', 'Connected', '46 sent · 6 replies', 'Street Lights · quality Green'),
                       prow('whatsapp', '+92 300 8411 207', 'Backup', 'Flagged', '2 sent · 0 replies', 'SL Crew · quality Yellow')])
    push = table(heads, [prow('expo', 'Expo', 'Main', 'Healthy', '2,960 sent', 'The crew app'),
                         prow('firebase', 'Firebase Cloud Messaging', 'Android', 'Idle', '0 sent', 'For a native Android build'),
                         prow('apple', 'Apple Push Notification service', 'iOS', 'Idle', '0 sent', 'For a native iOS build')])
    main = (f'{head}{card("Email", email, flush=True)}{card("SMS", sms, flush=True)}'
            f'{card("WhatsApp", wa, desc="Numbers on Meta’s WhatsApp Business Cloud API: messages out, replies and files in.", flush=True)}'
            f'{card("Push notifications", push, flush=True)}')
    rail = (rail_section('Floor’s built-in email', '<p class="type-caption fl-muted" style="margin:0">A small monthly allowance for getting started. Not used since Resend was added on 14 Oct.</p>') +
            rail_section('Secrets', '<p class="type-caption fl-muted" style="margin:0">API keys are sealed when you save them and never shown again. Edit a provider to replace one.</p>') +
            rail_section('WhatsApp numbers', '<p class="type-caption fl-muted" style="margin:0">Floor checks each number with Meta and shows its state. A flagged number should send less, and only to people who expect it.</p>') +
            rail_section('This month', props([('Email', '31,920 of no limit'), ('SMS', '8,204 · about $41'), ('WhatsApp', '1,306 · 188 replies'), ('Push', '74,118')])))
    return page_board(t, 'messages', 'Providers', ('Messages', 'Providers'), with_rail(main, rail, 'Provider notes'))


def board_templates(t):
    head = page_head('Templates', f'Reusable emails, texts and pushes. Your backend sends one with {mono("cx.notify")}; rules send them too.',
                     btn('New template', 'primary', ic='plus'))
    def ch(c):
        return {'Email': f'{I("mail", 14)} Email', 'SMS': f'{I("smartphone", 14)} SMS', 'Push': f'{I("bell", 14)} Push'}[c]
    rows = [[cell2(mono('sl_fault_alert'), 'Fault at {{device}}'), f'<span class="r10-devcell">{ch("SMS")}</span>', 'English, اردو', f'Rule {mono("lamp-dark")}', muted('2 d ago')],
            [cell2(mono('sl_outage_report'), 'Last night’s outages'), f'<span class="r10-devcell">{ch("Email")}</span>', 'English', f'{mono("daily-report")} job', muted('Today 06:00')],
            [cell2(mono('sl_crew_job'), 'New job at {{pole}}'), f'<span class="r10-devcell">{ch("Push")}</span>', 'English, اردو', 'Your backend', muted('14:12')],
            [cell2(mono('sl_zone_offline'), '{{count}} devices offline in {{zone}}'), f'<span class="r10-devcell">{ch("SMS")}</span>', 'English', f'Rule {mono("zone-offline")}', muted('11:24')],
            [cell2(mono('sl_monthly_energy'), 'Energy used in {{month}}'), f'<span class="r10-devcell">{ch("Email")}</span>', 'English', f'{mono("weekly-energy")} job', muted('1 Dec')]]
    tpl = table([('Template', '34%', ''), ('Channel', '13%', ''), ('Languages', '15%', ''), ('Sent by', '22%', ''), ('Last sent', '16%', 'fl-right')], rows, sel=0)
    bar = toolbar(search_box('Find a template', '260px'), segmented('Channel', ['All', 'Email', 'SMS', 'Push'], 'All'), end=muted('5 templates'))
    sms = (f'<div class="r10-tplprev"><div class="r10-tplprev__col"><span class="r10-tplprev__lang">English</span><div class="r10-bubble-sms">Fault at <b>SL-LT-0418</b> (Model Town). Lamp draws 0 W since 18:12. Open: lights.yarrel.com/d/SL-LT-0418</div></div>'
           f'<div class="r10-tplprev__col" dir="rtl"><span class="r10-tplprev__lang">اردو</span><div class="r10-bubble-sms"><b>SL-LT-0418</b> (ماڈل ٹاؤن) میں خرابی۔ لیمپ 18:12 سے بند ہے۔</div></div></div>'
           f'<div class="r10-msgedit__fills">Variables {mono("{{device}}")} {mono("{{zone}}")} {mono("{{since}}")} {mono("{{link}}")} <span class="fl-faint">· 112 of 160 characters, 1 SMS</span></div>')
    main = (f'{head}<section class="fl-card fl-card--flush" style="overflow:hidden" aria-label="Templates">{bar}{tpl}</section>'
            f'{card(f"{mono('sl_fault_alert')} · preview", sms, end=f"<span style=display:flex;gap:8px>{btn('Send a test', 'ghost', 'sm')}{btn('Edit', 'secondary', 'sm', ic='pencil')}</span>")}')
    code = ('<pre class="fl-code r10-cmd" style="font-size:11.5px;line-height:18px">cx.notify(\n  Notification::sms(&amp;crew.phone)\n'
            '    .template("sl_fault_alert")\n    .var("device", &amp;id)\n    .lang("ur"),\n).await?;</pre>')
    rail = (rail_section('Send one from your backend', code + '<p class="type-caption fl-muted" style="margin:var(--space-2) 0 0">Floor queues it, retries, and falls back to the backup provider.</p>') +
            rail_section('Languages', '<p class="type-caption fl-muted" style="margin:0">Floor picks the person’s language when the template has it, and English when not.</p>'))
    return page_board(t, 'messages', 'Templates', ('Messages', 'Templates'), with_rail(main, rail, 'Sending templates'))


def board_msglog(t):
    head = page_head('Message log', 'Every email, SMS and push Street Lights sent, and what happened to it. Kept 30 days.', btn('Export', 'secondary', ic='download'))
    bar = toolbar(search_box('Search by person, address or template', '300px'), segmented('Status', ['All', 'Queued', 'Sent', 'Delivered', 'Failed'], 'All'),
                  select('Channel', 'Every channel', '150px'), end=muted('Today · 4,774 messages'))
    def st(s):
        return badge(s, {'Delivered': 'success', 'Sent': 'info', 'Queued': 'neutral', 'Failed': 'danger', 'Retried': 'warning'}[s])
    rows = [('14:32:09', 'SMS', 'Sara Khan', mono('sl_fault_alert'), 'Vonage', 'Delivered', False),
            ('14:32:07', 'SMS', 'Sara Khan', mono('sl_fault_alert'), 'Twilio', 'Failed', True),
            ('14:30:41', 'Push', 'Usman Tariq · crew app', mono('sl_crew_job'), 'Expo', 'Delivered', False),
            ('14:28:02', 'Email', 'hina@modeltown.pk', mono('auth_invite'), 'Resend', 'Delivered', False),
            ('14:27:55', 'Email', 'bilal@gulbergresidency.pk', mono('auth_email_code'), 'Resend', 'Sent', False),
            ('14:12:18', 'Push', 'Kamran Shah · crew app', mono('sl_crew_job'), 'Expo', 'Delivered', False),
            ('11:24:30', 'SMS', 'Ali', mono('sl_zone_offline'), 'Twilio', 'Delivered', False)]
    icon = {'SMS': 'smartphone', 'Email': 'mail', 'Push': 'bell'}
    trs = []
    for ts, c, to, tpl, via, s, open_ in rows:
        trs.append(f'<tr{" class=r10-logrow" if not open_ else " class=\"r10-logrow is-open\""}><td class="r10-logts" style="font-family:var(--font-mono)">{ts}</td>'
                   f'<td><span class="r10-devcell">{I(icon[c], 14, style="color:var(--muted-foreground)")}{c}</span></td><td>{to}</td><td>{tpl}</td><td>{brand_cell(via.lower(), via)}</td><td>{st(s)}</td></tr>')
        if open_:
            det = props([('twilio said', '429 Too Many Requests'), ('then', 'Vonage sent it, 14:32:09'), ('sent by', f'Rule {mono("lamp-dark")}'),
                         ('message', mono('msg_4TQ81Z')), ('device', mono('SL-LT-0418')), ('tries', '2')])
            trs.append(f'<tr class="r10-logdetail"><td></td><td colspan="5"><div class="r10-logfields">{det}<div class="r10-logfields__acts">'
                       f'{btn("See the text", "secondary", "sm")}{btn("Open the provider", "ghost", "sm", href=t.link("R10-Providers"))}</div></div></td></tr>')
    log = (f'<div class="fl-table-wrap"><table class="fl-table r10-msgtable" style="width:100%;table-layout:fixed"><thead><tr>'
           f'<th scope="col" style="width:96px"><span>Time</span></th><th scope="col" style="width:100px"><span>Channel</span></th><th scope="col"><span>To</span></th>'
           f'<th scope="col" style="width:22%"><span>Template</span></th><th scope="col" style="width:12%"><span>Through</span></th><th scope="col" style="width:11%"><span>Status</span></th>'
           f'</tr></thead><tbody>{"".join(trs)}</tbody></table></div>')
    stats = strip([('Sent today', '4,774', '', 'Email 1,412 · SMS 402 · Push 2,960', '', None), ('Delivered', '99.1', '%', 'Of those that report back', 'success', None),
                   ('Failed today', '6', '', '5 sent again through a backup', '', None), ('Waiting', '0', '', 'Nothing queued', '', None)], n=4)
    main = f'{head}{stats}<section class="fl-card fl-card--flush" style="overflow:hidden" aria-label="Messages">{bar}{log}{pager("7 of 4,774, newest first", 4774)}</section>'
    return page_board(t, 'messages', 'Message log', ('Messages', 'Message log'), f'<div class="r10-page"><div class="r10-main">{main}</div></div>')


def board_emaildomains(t):
    head = page_head('Email domains', 'Domains Street Lights sends email from. Floor checks their DNS so mail lands in the inbox, not spam.',
                     btn('Add sending domain', 'primary', ic='plus'))
    def chk(s):
        return badge(s, {'Pass': 'success', 'Wrong value': 'warning', 'Missing': 'danger', 'Waiting': 'neutral'}[s])
    doms = table([('Domain', '30%', ''), ('DKIM', '14%', ''), ('SPF', '14%', ''), ('Return path', '16%', ''), ('Used by', '26%', '')],
                 [[cell2(mono('lights.yarrel.com'), 'Checked 14:00'), chk('Pass'), chk('Pass'), chk('Pass'), 'Every email'],
                  [cell2(mono('alerts.lights.yarrel.com'), 'Added today 13:40'), chk('Pass'), chk('Wrong value'), chk('Missing'), muted('Nothing yet')]], sel=1)
    recs = table([('Type', '10%', ''), ('Name', '30%', ''), ('Value', '46%', ''), ('Now', '14%', '')],
                 [[mono('TXT'), mono('alerts.lights.yarrel.com'), f'<span class="r10-ellipsis">{mono("v=spf1 include:_spf.resend.com ~all")}</span>', chk('Wrong value')],
                  [mono('MX'), mono('send.alerts'), f'<span class="r10-ellipsis">{mono("feedback-smtp.eu-west-1.amazonses.com")}</span>', chk('Missing')]])
    fix = (f'<div class="fl-callout" style="margin:0 var(--space-5) var(--space-4)">{chip_icon("info")}<div><div class="fl-callout__title">Two records to fix at your DNS host</div>'
           f'SPF has {mono("include:_spf.google.com")} instead. Change it to the value below. Floor checks again every 10 minutes.</div></div>')
    dns = f'<section class="fl-card fl-card--flush" style="overflow:hidden" aria-label="DNS records for alerts.lights.yarrel.com"><div class="fl-card__header"><div><h2 class="fl-card__title">{mono("alerts.lights.yarrel.com")}</h2><p class="fl-card__desc">Add these at your DNS host.</p></div>{btn("Check now", "secondary", "sm", ic="refresh-cw")}</div>{fix}{recs}</section>'
    senders = table([('From', '44%', ''), ('Name people see', '30%', ''), ('Domain', '26%', '')],
                    [[mono('no-reply@lights.yarrel.com'), 'Street Lights', mono('lights.yarrel.com')],
                     [mono('reports@lights.yarrel.com'), 'Street Lights reports', mono('lights.yarrel.com')]])
    main = (f'{head}{card("Domains", doms, flush=True)}{dns}'
            f'{card("Senders", senders, desc="The From address and name people see.", flush=True, end=btn("Add sender", "secondary", "sm", ic="plus"))}')
    rail = (rail_section('Today', props([('Sent', '1,412'), ('Bounced', '4'), ('Spam reports', '0')])) +
            rail_section('Suppressed addresses', props_stack([(mono('old.crew@cliftonworks.pk'), 'Bounced 3 times · 2 Dec'), (mono('test@example.com'), 'Added by Ali')]) +
                         f'<div style="margin-top:var(--space-3)">{btn("See all 9", "ghost", "sm")}</div>'))
    return page_board(t, 'messages', 'Email domains', ('Messages', 'Email domains'), with_rail(main, rail, 'Email health'))


def board_webhooks(t):
    head = page_head('Webhooks', 'Floor posts events to your endpoints, signed, and retries until they answer 2xx.', btn('Add endpoint', 'primary', ic='plus'))
    eps = table([('Endpoint', '40%', ''), ('Events', '30%', ''), ('Success, 24 h', '16%', 'fl-right'), ('Status', '14%', 'fl-right')],
                [[cell2(mono('https://lights.yarrel.com/api/hooks/floor'), 'The api'), f'{mono("rule.*")}, {mono("alert.*")}, {mono("device.offline")}', '99.8%', badge('Active', 'success')],
                 [cell2(mono('https://ops.cliftonworks.pk/floor'), 'Clifton Works’ crew system'), f'{mono("rule.fired")} in Clifton', '71.4%', badge('Retrying', 'warning')]])
    def res(s, code):
        return f'{badge(s, {"Delivered": "success", "Retrying": "warning", "Failed": "danger"}[s])} <span class="fl-faint type-caption">{code}</span>'
    dels = table([('Time', '12%', ''), ('Event', '20%', ''), ('Endpoint', '26%', ''), ('Result', '28%', ''), ('', '14%', 'fl-right')],
                 [[muted('14:32:06'), mono('rule.fired'), mono('lights.yarrel.com'), res('Delivered', '200 · 41 ms'), btn('Payload', 'ghost', 'sm')],
                  [muted('14:32:06'), mono('rule.fired'), mono('ops.cliftonworks.pk'), res('Retrying', '503 · 3 of 8'), btn('Send now', 'secondary', 'sm')],
                  [muted('11:24:31'), mono('alert.fired'), mono('lights.yarrel.com'), res('Delivered', '200 · 38 ms'), btn('Payload', 'ghost', 'sm')],
                  [muted('11:24:30'), mono('device.offline'), mono('lights.yarrel.com'), res('Delivered', '200 · 44 ms'), btn('Payload', 'ghost', 'sm')]])
    bar = toolbar(segmented('Status', ['All', 'Failed', 'Retrying', 'Delivered'], 'All'), end=muted('Kept 7 days'))
    main = (f'{head}{card("Endpoints", eps, flush=True, end=muted("2 endpoints"))}'
            f'<section class="fl-card fl-card--flush" style="overflow:hidden" aria-labelledby="h-dels"><div class="fl-card__header"><div><h2 class="fl-card__title" id="h-dels">Deliveries</h2></div></div>{bar}{dels}</section>')
    code = ('<pre class="fl-code r10-cmd" style="font-size:11.5px;line-height:18px">Floor-Signature: t=1797497239,\n  v1=hex(HMAC-SHA256(secret,\n     "&lt;t&gt;.&lt;body&gt;"))</pre>')
    rail = (rail_section('Check the signature', code + '<p class="type-caption fl-muted" style="margin:var(--space-2) 0 0">Refuse a request older than 5 minutes. Each endpoint has its own secret.</p>') +
            rail_section('Retries', props([('Tries', 'Up to 8'), ('Over', 'About 24 hours'), ('Then', 'Failed, kept 7 days')])))
    return page_board(t, 'messages', 'Webhooks', ('Messages', 'Webhooks'), with_rail(main, rail, 'Verifying webhooks'))


# ================================================================= Settings: environments, variables, access
def board_envs(t):
    head = page_head('Environments', 'Each one deploys from its own branch and keeps its own data. Pull requests don’t deploy.', btn('New environment', 'primary', ic='plus'))
    def env(name, tone, branch, addr, data, devices, last, actions):
        return (f'<section class="fl-card" style="overflow:hidden" aria-label="{name}"><div class="fl-card__header"><div class="r10-envtitle">'
                f'<span class="fl-dot fl-dot--{tone}" aria-hidden="true"></span><h2 class="fl-card__title">{mono(name)}</h2></div>{actions}</div>'
                f'<div class="fl-card__body"><div class="r10-envgrid">'
                f'<div><span class="r10-envgrid__k">Deploys from</span><span class="r10-envgrid__v">{I("git-branch", 14)}{mono(branch)}</span></div>'
                f'<div><span class="r10-envgrid__k">Address</span><span class="r10-envgrid__v">{mono(addr)}</span></div>'
                f'<div><span class="r10-envgrid__k">Database</span><span class="r10-envgrid__v">{data[0]}</span></div>'
                f'<div><span class="r10-envgrid__k">Files</span><span class="r10-envgrid__v">{data[1]}</span></div>'
                f'<div><span class="r10-envgrid__k">Devices</span><span class="r10-envgrid__v">{devices}</span></div>'
                f'<div><span class="r10-envgrid__k">Last deploy</span><span class="r10-envgrid__v">{last}</span></div></div></div></section>')
    prod = env('production', 'online', 'main', 'lights.yarrel.com', (f'{mono("sl")} and its cache', '31.6 GB'), '307 approved',
               f'{mono("api")} {mono("4e1c9a2")} · today 08:02', f'<span class="fl-faint type-caption">Since 12 Oct</span>')
    stag = env('staging', 'online', 'staging', 'staging.lights.yarrel.com', (f'{mono("sl_staging")} and its cache', '1.2 GB'), '4 test gateways',
               f'{mono("api")} {mono("9b07d1e")} · 2 h ago', f'<span class="r10-actions">{btn("Deploys", "ghost", "sm", href=t.link("R10-Deploys"))}<button type="button" class="r10-iconbtn" aria-label="Actions for staging">{I("ellipsis", 15)}</button></span>')
    main = f'{head}{prod}{stag}'
    gets = ''.join(f'<li><span class="r10-vhist__v">{I(ic, 14)}</span><span class="r10-vhist__body"><span>{a}</span><span class="r10-vhist__when">{b}</span></span></li>' for ic, a, b in
                   [('database', 'Its own database and cache', 'Empty at first, or a copy you load'), ('folder', 'Its own files', 'Nothing shared with production'),
                    ('cpu', 'Its own devices', 'A test gateway can’t join production'), ('key-round', 'Its own secrets', 'So a test never uses a real key')])
    rail = (rail_section('What each one gets', f'<ol class="r10-vhist">{gets}</ol>') +
            rail_section('Variables', f'<p class="type-caption fl-muted" style="margin:0">New environments can copy production’s variables, but never its secrets. <a class="r10-link" href="{t.link("R10-Variables")}">Variables and secrets</a></p>'))
    return page_board(t, 'settings', 'Environments', ('Settings', 'Environments'), with_rail(main, rail, 'What environments keep apart'))


def board_variables(t):
    head = page_head('Variables and secrets', 'For deploys: environment variables, applied on the next deploy. For apps: values read while they run. Secure values can’t be read back.')
    def kind(secret):
        return badge('Secret', 'brand') if secret else badge('Variable')
    def val(v, secret=False):
        return muted('Secret, can’t be shown') if secret else f'<span class="r10-trunc">{mono(v)}</span>'
    def act(n, secret=False):
        return f'<span class="r10-actions" style="justify-content:flex-end">{btn("Replace" if secret else "Change", "secondary", "sm")}<button type="button" class="r10-iconbtn" aria-label="More for {n}">{I("ellipsis", 15)}</button></span>'
    cols = [('Name', '29%', ''), ('Kind', '11%', ''), ('Value', '34%', ''), ('Changed', '10%', ''), ('', '16%', 'fl-right')]
    def row(n, v, when, secret=False):
        return [mono(n), kind(secret), val(v, secret), muted(when), act(n, secret)]
    deploy = table(cols, [row('PUBLIC_API_URL', 'https://lights.yarrel.com/api', '12 Oct'),
                          row('MAP_STYLE_URL', 'https://tiles.openfreemap.org/…', '2 Nov'),
                          row('DIMMING_ENABLED', 'true', '2 Dec'),
                          row('WEATHER_API_KEY', '', '9 Dec', True)])
    deploy += '<p class="r10-cardnote">Each environment has its own. A change reaches apps and sites on their next deploy.</p>'
    apps = table(cols, [row('CREW_APP_SIGNING_KEY', '', '12 Oct', True),
                        row('MAPS_KEY', '', '28 Nov', True),
                        row('REPORT_TIMEZONE', 'Asia/Karachi', '3 Dec'),
                        row('REPORTS_SFTP_PASSWORD', '', '9 Dec', True)])
    floorvars = table([('Name', '30%', ''), ('What it is', '70%', '')],
                      [[mono('PORT'), muted('The port your app listens on')],
                       [mono('DATABASE_URL'), muted(f'The {mono("sl")} database, unless you set your own')],
                       [mono('FLOOR_CACHE_URL'), muted(f'The project’s cache. {mono("REDIS_URL")} too, unless you set your own')],
                       [mono('FLOOR_PROJECT'), muted(f'{mono("sl")}')],
                       [mono('FLOOR_ENVIRONMENT'), muted(f'{mono("production")}')]])
    main = (f'{head}{card("For deploys", deploy, desc="Environment variables that apps and sites get when they deploy.", flush=True, end=btn("Add", "secondary", "sm", ic="plus"))}'
            f'{card("For apps", apps, desc="Values that apps and Floor services read while they run.", flush=True, end=btn("Add", "secondary", "sm", ic="plus"))}'
            f'{card("Set by Floor", floorvars, desc=f"Every deploy gets these. Names starting {mono('FLOOR_')} and {mono('PORT')} are Floor’s.", flush=True)}')
    code = '<pre class="fl-code r10-cmd" style="font-size:11.5px;line-height:18px">let key = cx.secret("MAPS_KEY")\n    .await?;</pre>'
    rail = (rail_section('Reading a value for apps', code + '<p class="type-caption fl-muted" style="margin:var(--space-2) 0 0">Plain values and secrets read the same way. A change reaches running apps without a deploy.</p>') +
            rail_section('Secure values', '<p class="type-caption fl-muted" style="margin:0">Turn on Secure for keys and passwords. They’re encrypted, and can only be replaced, never shown again.</p>') +
            rail_section('From the CLI', f'<pre class="fl-code r10-cmd" style="font-size:11.5px;line-height:18px">floor secrets set sl \\\n  REPORT_TIMEZONE \\\n  --value Asia/Karachi --plain</pre>'))
    return page_board(t, 'settings', 'Variables and secrets', ('Settings', 'Variables and secrets'), with_rail(main, rail, 'How values reach your code'))


def board_access(t):
    head = page_head('Sign-in and access', 'Who works on Street Lights, and the apps that sign its users in.', btn('Invite someone', 'primary', ic='user-plus'))
    team = table([('Person', '40%', ''), ('Role', '20%', ''), ('Joined', '20%', ''), ('', '20%', 'fl-right')],
                 [[person_cell('A', 'Ali', 'That’s you'), 'Owner', muted('12 Oct'), ''],
                  [person_cell('SK', 'Sara Khan', 'sara@yarrel.com'), select('Role', 'Developer', '140px'), muted('14 Oct'), f'<button type="button" class="r10-iconbtn" aria-label="Actions for Sara Khan">{I("ellipsis", 15)}</button>'],
                  [person_cell('OF', 'Omar Farooq', 'omar@yarrel.com'), select('Role', 'Developer', '140px'), badge('Invited', 'info'), btn('Resend', 'ghost', 'sm')]])
    clients = table([('App', '34%', ''), ('Kind', '18%', ''), ('Client ID', '30%', ''), ('', '18%', 'fl-right')],
                    [[cell2('Street Lights dashboard', mono('https://lights.yarrel.com/callback')), 'Web, with a secret', mono('cl_sl_dash_7Q2M'), btn('Edit', 'ghost', 'sm')],
                     [cell2('Crew app', mono('streetlights://auth')), 'Phone app, PKCE', mono('cl_sl_crew_K81Z'), btn('Edit', 'ghost', 'sm')]])
    roles = props([('Product roles', f'Admin, Technician, Viewer · <a class="r10-link" href="{t.link("R10-Roles")}">Edit in Auth</a>')])
    main = (f'{head}{card("Your team · 3", team, desc="Owners can delete the project and change billing. Developers do everything else.", flush=True)}'
            f'{card("Sign-in clients", clients, desc="Apps that sign Street Lights’ users in with OpenID Connect.", flush=True, end=btn("Add client", "secondary", "sm", ic="plus"))}'
            f'{card("Roles your users hold", roles)}')
    rail = (rail_section('Team sign-in', props([('Two-step', 'Required for owners'), ('Sessions', '30 days')])) +
            rail_section('Recent access', f'<ul class="r10-events">' + ''.join(f'<li><i style="--c:var(--faint)"></i><div class="r10-events__text"><b>{a}</b><span>{b}</span></div></li>' for a, b in
                         [('Omar Farooq invited', 'By Ali · today 10:12'), ('Crew app secret rolled', 'By Sara Khan · 9 Dec'), ('Sara Khan joined', '14 Oct')]) + '</ul>'))
    return page_board(t, 'settings', 'Sign-in and access', ('Settings', 'Sign-in and access'), with_rail(main, rail, 'Team access'))


# ================================================================= 11 AI tool access (Floor MCP)
TOOL_CMD = {
    'Claude Code': 'claude mcp add --transport http floor \\\n  https://app.usefloor.dev/mcp',
}


def floor_tile(size=26):
    return f'<span class="r10-logotile r10-logotile--lg">{mark(size)}</span>'


def tool_tile(slug, size=26, icon_name=None):
    inner = logo(slug, size) if slug else I(icon_name or 'plug', size - 4)
    return f'<span class="r10-logotile r10-logotile--lg">{inner}</span>'


def consent_pair(slug, icon_name=None):
    return (f'<div class="r10-consent__pair" aria-hidden="true">{tool_tile(slug, icon_name=icon_name)}'
            f'<span class="r10-consent__link"><i></i>{I("link", 13)}<i></i></span>{floor_tile()}</div>')


def radio_card(title, desc, on=False, tag='', extra='', disabled=False, name='r'):
    t_ = f' <span class="fl-badge fl-badge--neutral" style="margin-left:6px">{tag}</span>' if tag else ''
    return (f'<label class="r10-radio{" is-on" if on else ""}{" is-disabled" if disabled else ""}"><input type="radio" name="{name}"{" checked" if on else ""}{" disabled" if disabled else ""}>'
            f'<span class="r10-radio__text"><b>{title}{t_}</b><span>{desc}</span>{extra}</span></label>')


def proj_checks(picked):
    rows = [('SL', 'var(--project-orange)', 'Street Lights', 'sl'), ('SA', 'var(--info)', 'Smart Access Control', 'sac')]
    return ('<div class="r10-consent__projects">' + ''.join(
        f'<label class="r10-consent__proj"><input class="fl-checkbox" type="checkbox"{" checked" if n in picked else ""}>'
        f'<span class="fl-project-dot" style="background:{c}" aria-hidden="true">{ab}</span><span>{n}</span>{mono(s)}</label>'
        for ab, c, n, s in rows) + '</div>')


_CID = [0]


def consent_card(slug, name, asks_change=True, picked=('Street Lights',), sends_to='127.0.0.1:33418 on this computer',
                 checked_addr=False, unknown=False, team_limit=False, compact=False):
    _CID[0] += 1
    u = _CID[0]
    who = (f'<div class="r10-consent__who"><span class="fl-avatar fl-avatar--sm">A</span><span><b>Ali</b> · Owner of Yarrel</span>'
           f'<a class="r10-link type-caption" href="#">Not you?</a></div>')
    name_html = f'<span class="fl-mono">{name}</span>' if unknown else name
    title = f'Allow {name_html} to use Floor as you?'
    sub = (f'{name_html} asked to reach your projects through Floor’s MCP server. It can only do what you allow here.')
    where_badge = (badge('Address checked by Floor', 'success', ic='badge-check') if checked_addr else '')
    projects = (f'<div class="r10-consent__sec"><span class="r10-consent__label">Projects it can reach</span><div class="r10-radios">'
                f'{radio_card("All of Yarrel’s projects", "Now and any you add later.", name=f"p{u}")}'
                f'{radio_card("Only the ones I pick", "" if picked else "Pick at least one.", on=True, extra=proj_checks(picked), name=f"p{u}")}</div></div>')
    limit = ('<span class="r10-consent__note">Yarrel’s owners allow AI tools to look only.</span>' if team_limit else '')
    access = (f'<div class="r10-consent__sec"><span class="r10-consent__label">What it can do</span><div class="r10-radios">'
              f'{radio_card("Look only", "Projects, deploys, logs, metrics, alerts and devices.", on=not asks_change or team_limit, name=f"a{u}")}'
              f'{radio_card("Look and change", "Also deploy and roll back, change settings and send commands to devices, as you can in the console.", on=asks_change and not team_limit, tag="Asked for" if asks_change else "", extra=limit, disabled=team_limit, name=f"a{u}")}'
              f'</div><span class="r10-consent__never">{I("lock", 13)}Never: read secret values or delete a project. Those need you in the console.</span></div>')
    stay = (f'<div class="r10-consent__sec r10-consent__row"><span class="r10-consent__label">Stays connected</span>{select("Stays connected", "30 days", "150px")}</div>')
    if unknown:
        warn = (f'<div class="fl-callout r10-consent__warn">{chip_icon("triangle-alert", "warning")}<div><div class="fl-callout__title">Floor can’t check who this is</div>'
                f'It named itself <span class="fl-mono">{name}</span> and sends the answer to {sends_to}. If you didn’t just start it yourself, cancel.</div></div>')
    else:
        warn = (f'<div class="fl-callout r10-consent__warn">{chip_icon("monitor" if "computer" in sends_to else "globe")}<div>'
                f'<div class="fl-callout__title">Floor sends the answer to {sends_to} {where_badge}</div>'
                f'Only allow this if you started it from {name} just now.</div></div>')
    acts = f'<div class="r10-consent__acts">{btn("Cancel", "secondary")}{btn("Allow", "primary", extra=" disabled" if not picked else "")}</div>'
    body = (f'{consent_pair(slug, "plug" if unknown else None)}<h1 class="r10-consent__title">{title}</h1><p class="r10-consent__sub">{sub}</p>{who}'
            f'{projects}{access}{"" if compact else stay}{warn}{acts}')
    return f'<section class="r10-consent" aria-label="Allow an AI tool">{body}</section>'


def consent_page(t, card_html):
    top = (f'<header class="r10-auth__top"><a href="#" aria-label="Floor">{lockup(22)}</a><span class="r10-grow"></span>'
           f'<span class="type-caption fl-muted">app.usefloor.dev</span></header>')
    foot = ('<p class="r10-auth__foot">Everything it does goes in Yarrel’s audit log under your name. '
            '<a class="r10-link" href="#">Disconnect it</a> any time from AI tools.</p>')
    return f'<div class="fl r10-auth" data-theme="{t.name}">{top}<main class="r10-auth__main">{card_html}{foot}</main></div>'


def board_mcp_allow(t):
    return consent_page(t, consent_card('claudecode', 'Claude Code'))


def mini_result(slug, icon_name, tone, title, text, extra=''):
    return (f'<section class="r10-consent r10-consent--done">{consent_pair(slug)}'
            f'<span class="r10-consent__state">{chip_icon(icon_name, tone)}</span><h1 class="r10-consent__title">{title}</h1>'
            f'<p class="r10-consent__sub">{text}</p>{extra}</section>')


def board_mcp_states(t):
    def fr(kind, what, inner):
        return frame(kind, what, f'<div class="r10-cframe">{inner}</div>')
    frames = ''.join([
        fr('Unknown tool', 'a name Floor can’t check', consent_card(None, 'deploy-helper', asks_change=False, picked=(), unknown=True,
                                                                  sends_to='127.0.0.1:51234 on this computer', compact=True)),
        fr('Team rule', 'owners allow look only', consent_card('codex', 'Codex', team_limit=True, sends_to='127.0.0.1:1455 on this computer', compact=True)),
        fr('Hosted tool', 'an address Floor knows', consent_card('openai', 'ChatGPT', asks_change=False, picked=('Smart Access Control',),
                                                                sends_to='chatgpt.com', checked_addr=True, compact=True)),
        fr('Allowed', 'back to the tool', mini_result('claudecode', 'circle-check', 'success', 'Claude Code is connected',
                                                       'Go back to Claude Code. You can close this tab.',
                                                       props([('Can', 'Look and change'), ('Projects', 'Street Lights'), ('Until', '16 Jan 2027')]))),
        fr('Cancelled', 'nothing was shared', mini_result('claudecode', 'circle-x', '', 'Claude Code wasn’t connected',
                                                           'It got nothing from Floor. If you meant to allow it, start again from Claude Code.')),
        fr('Ran out', 'old or used link', mini_result('claudecode', 'clock', 'warning', 'This request has run out',
                                                       'A request lasts 10 minutes and works once. Start again from Claude Code to get a new one.')),
    ])
    head = ('<header class="r10-sheet__head"><span class="type-overline fl-faint">Round 10 · AI tools</span>'
            '<h1 class="type-title-1" style="color:var(--heading)">Allowing an AI tool: the other cases</h1>'
            '<p class="type-body fl-muted">A tool Floor can’t check, a team that allows look only, a hosted tool like ChatGPT, and what people see after they choose.</p></header>')
    return f'<div class="fl r10-sheet" data-theme="{t.name}">{head}<div class="r10-frames r10-frames--3">{frames}</div></div>'


AI_TOOLS = [('claudecode', 'Claude Code', 'This computer', 'Look and change', 'Street Lights', '2 min ago', '16 Jan', False),
            ('claude', 'Claude', 'claude.ai', 'Look only', 'All projects', 'Yesterday', '28 Dec', False),
            ('openai', 'ChatGPT', 'chatgpt.com', 'Look only', 'Smart Access Control', '6 Dec', '26 Dec', False),
            ('cursor', 'Cursor', 'This computer', 'Look and change', 'Street Lights', '20 Nov', 'Ran out', True)]


def account_board(t, crumbs_, body):
    return shell(t, team_sidebar(t, 'AI tools'), panehead(*crumbs_, pill=False) + body, mobile=mobilebar(crumbs_[-1], 'Yarrel', band=False))


def board_ai_tools(t):
    head = page_head('AI tools', 'AI tools you let use Floor as you, through Floor’s MCP server. What they do goes in Yarrel’s audit log under your name.',
                     btn('Connect a tool', 'primary', ic='plus'))
    stats = strip([('Connected', '3', '', '1 ran out on 2 Dec', '', None), ('Calls this week', '1,204', '', 'Mostly logs and deploys', '', None),
                   ('Changes made', '38', '', 'Deploys, rollbacks, settings', '', None), ('Refused', '5', '', 'Asked for more than allowed', 'warning', None)], n=4)
    rows = []
    for slug, name, where, acc, proj, used, until, gone in AI_TOOLS:
        tool = (f'<span class="r10-person">{logo_tile(slug)}<span class="r10-vhist__body"><a class="r10-cell-link" href="{t.link("R10-AiTool") if slug == "claudecode" else "#"}">{name}</a>'
                f'<span class="r10-vhist__when">{where}</span></span></span>')
        accb = badge(acc, 'warning' if acc == 'Look and change' else 'neutral')
        act = (btn('Remove', 'ghost', 'sm') if gone else btn('Disconnect', 'ghost', 'sm'))
        rows.append([tool, muted(accb) if gone else accb, muted(proj) if gone else proj, muted(used), muted(until) if gone else until,
                     f'<span class="r10-actions" style="justify-content:flex-end">{act}</span>'])
    tbl = table([('Tool', '25%', ''), ('Can', '17%', ''), ('Projects', '22%', ''), ('Last used', '12%', ''), ('Until', '10%', ''), ('', '14%', 'fl-right')], rows)
    tools = ''.join(f'<button type="button" class="fl-segment r10-seglogo" role="radio" aria-checked="{"true" if n == "Claude Code" else "false"}">{logo(s, 14)}{n}</button>'
                    for s, n in [('claudecode', 'Claude Code'), ('codex', 'Codex'), ('cursor', 'Cursor'), ('openai', 'ChatGPT'), ('claude', 'Claude')])
    connect = (f'<div class="fl-segmented" role="radiogroup" aria-label="AI tool">{tools}</div>'
               f'<pre class="fl-code r10-cmd" style="font-size:12px;line-height:19px;margin:var(--space-3) 0 var(--space-2)">{TOOL_CMD["Claude Code"]}</pre>'
               '<p class="type-caption fl-muted" style="margin:0">Then type <span class="fl-mono">/mcp</span> in Claude Code. It opens Floor in your browser and asks you to allow it. Nothing to copy or paste.</p>')
    main = (f'{head}{stats}{card("Connected", tbl, desc="A row opens what that tool did.", end=segmented("Show", ["Yours", "Everyone in Yarrel"], "Yours"), flush=True)}'
            f'{card("Connect a tool", connect, desc="Floor’s MCP server is at app.usefloor.dev/mcp.")}')
    rules = props_stack([('Who can connect', 'Owners and developers'), ('Most they can get', 'Look and change'), ('Longest', '90 days'),
                         ('When someone connects', 'Owners get an email')])
    rail = (rail_section('Yarrel’s rules', rules + f'<a class="r10-link type-caption" href="#">Change in Team settings</a>') +
            rail_section('Tokens', '<p class="type-caption fl-muted" style="margin:0 0 var(--space-2)">For scripts and CI, make a token instead. You have 2.</p>' + btn('Tokens', 'secondary', 'sm', ic='key-round')))
    return account_board(t, ('Yarrel', 'AI tools'), with_rail(main, rail, 'Rules for AI tools'))


def board_ai_tool(t):
    head = page_head(f'<span class="r10-titlelogo">{logo("claudecode", 26)}</span>Claude Code',
                     'Connected on 3 Dec from this computer. It can look and change, in Street Lights only.',
                     f'{btn("Change access", "secondary", ic="pencil")}{btn("Disconnect", "danger-outline", ic="unplug")}')
    stats = strip([('Calls this week', '812', '', 'Since Monday', '', None), ('Changes made', '14', '', '2 rollbacks, 12 settings', '', None),
                   ('Refused', '3', '', 'Outside what you allowed', 'warning', None), ('Last used', '2', 'min ago', '14:32 from Lahore', '', None)], n=4)
    def res(r):
        return badge(r, {'Done': 'success', 'Changed': 'info', 'Refused': 'danger'}[r])
    rows = [('14:32:10', 'search_logs', cell2('Errors in api, last hour', '41 lines'), 'Street Lights', 'Done', False),
            ('14:31:52', 'get_deployment', cell2('api 5d3a8f0', 'Building, step 3 of 6'), 'Street Lights', 'Done', False),
            ('14:29:07', 'call_api', cell2('Rolled api back to 4e1c9a2', 'POST /v1/projects/sl/deploys/…/promote'), 'Street Lights', 'Changed', False),
            ('14:27:40', 'call_api', cell2('Listed offline devices', 'GET /v1/projects/sac/devices'), 'Smart Access Control', 'Refused', True),
            ('14:20:03', 'list_projects', cell2('Sees 1 project', 'Street Lights'), '—', 'Done', False),
            ('14:19:58', 'whoami', cell2('Ali, look and change', 'Token flp_…8KQ2'), '—', 'Done', False)]
    trs = []
    for ts, tool, what, proj, r, open_ in rows:
        trs.append(f'<tr class="r10-logrow{" is-open" if open_ else ""}"><td class="r10-logts" style="font-family:var(--font-mono)">{ts}</td><td>{mono(tool)}</td>'
                   f'<td>{what}</td><td>{proj}</td><td>{res(r)}</td></tr>')
        if open_:
            trs.append('<tr class="r10-logdetail"><td></td><td colspan="4"><div class="r10-logfields"><p class="type-caption" style="margin:0;color:var(--foreground)">'
                       'Smart Access Control isn’t one of the projects you allowed. Floor answered 403, and told Claude Code why.</p>'
                       f'<div class="r10-logfields__acts">{btn("Allow this project too", "secondary", "sm")}</div></div></td></tr>')
    log = (f'<div class="fl-table-wrap"><table class="fl-table r10-msgtable" style="width:100%;table-layout:fixed"><thead><tr>'
           f'<th scope="col" style="width:108px"><span>Time</span></th><th scope="col" style="width:150px"><span>Tool</span></th><th scope="col"><span>What it did</span></th>'
           f'<th scope="col" style="width:18%"><span>Project</span></th><th scope="col" style="width:100px"><span>Result</span></th>'
           f'</tr></thead><tbody>{"".join(trs)}</tbody></table></div>')
    bar = toolbar(search_box('Search what it did', '240px'), segmented('Show', ['All', 'Changes', 'Refused'], 'All'), end=muted('Today · 214 calls'))
    main = (f'{head}{stats}<section class="fl-card fl-card--flush" style="overflow:hidden" aria-label="What it did">{bar}{log}'
            f'{pager("6 of 812 this week, newest first", 812)}</section>')
    access = props_stack([('Can', 'Look and change'), ('Projects', 'Street Lights'), ('Until', '16 Jan 2027, in 30 days'),
                          ('Sends answers to', '127.0.0.1 on your computer')])
    conn = props_stack([('Client', f'{mono("mcp_7Q2M…")} · named itself Claude Code'), ('Token', f'{mono("flp_…8KQ2")}'),
                        ('First connected', '3 Dec, 10:12 from Lahore')])
    rail = (rail_section('Access', access) + rail_section('Connection', conn) +
            rail_section('Disconnect', '<p class="type-caption fl-muted" style="margin:0">Stops it at once. To come back, Claude Code has to ask again and you’ll see the allow page.</p>'))
    return account_board(t, ('Yarrel', 'AI tools', 'Claude Code'), with_rail(main, rail, 'Access and connection'))


# ================================================================= 12 Admin panel (admin.usefloor.dev)
# Floor's own owners watch the server, sign-ups, people, teams and money. Teams' projects stay theirs:
# names and totals here, and a look inside only through support access the team grants.
ADMIN_NAV = [
    (None, [('Overview', 'house', 'R10-AdminHome', None), ('Resources', 'server', 'R10-AdminResources', None),
            ('Usage', 'chart-column', 'R10-AdminUsage', None), ('Billing', 'credit-card', 'R10-AdminBilling', ('2', 'failed payments'))]),
    ('Accounts', [('Early access', 'inbox', 'R10-AdminEarly', ('6', 'waiting')), ('People', 'user', 'R10-AdminUsers', None),
                  ('Teams', 'users', 'R10-AdminTeams', None)]),
    ('Floor', [('Domains', 'globe', None, ('1', 'needs a look')), ('Feedback', 'message-square', None, ('3', 'new')),
               ('Backups', 'archive', None, None), ('Jobs', 'clock', None, None), ('CLI releases', 'package', None, None),
               ('Logs and alerts', 'activity', None, None), ('Audit log', 'scroll-text', None, None), ('Settings', 'sliders-horizontal', None, None)]),
]


def admin_sidebar(t, current):
    rows = []
    for section, items in ADMIN_NAV:
        if section:
            rows.append(f'<div class="fl-nav__section">{section}</div>')
        for label, ic, board, cnt in items:
            cur = ' aria-current="page"' if label == current else ''
            href = t.link(board) if board else '#'
            rows.append(f'<a class="fl-nav__row" href="{href}"{cur}>{I(ic, 15)}<span>{label}</span>{count(*cnt) if cnt else ""}</a>')
    top = (f'<div class="fl-side__top"><a class="fl-side__home" href="#" aria-label="Floor admin">{mark(18)}</a>'
           f'<span class="fl-side__slash" aria-hidden="true">/</span>'
           f'<span class="fl-team r10-adminchip"><span class="fl-team-tile r10-adminchip__tile" aria-hidden="true">{I("shield", 12)}</span>'
           f'<span>Admin</span></span></div>')
    foot = (f'<div class="fl-side__foot">'
            f'<a class="fl-nav__row" href="#">{I("book-open", 15)}<span>Docs</span>{I("arrow-up-right", 14, style="color:var(--faint)")}</a>'
            f'<button type="button" class="fl-account"><span class="fl-avatar">A</span><span class="fl-account__name">Ali</span>'
            f'<span class="fl-account__meta">Super user</span></button></div>')
    return (f'<aside class="fl-side r10-side" aria-label="Floor admin">{top}{search(t)}'
            f'<nav class="fl-nav r10-adminnav" aria-label="Floor admin">{"".join(rows)}</nav>{foot}</aside>')


def admin_board(t, current, crumbs_, body):
    return shell(t, admin_sidebar(t, current), panehead(*crumbs_, pill=False) + body,
                 mobile=mobilebar(crumbs_[-1], 'Floor admin', band=False))


def team_tile(ab, color, size=''):
    return f'<span class="r10-ttile{f" r10-ttile--{size}" if size else ""}" style="background:{color}" aria-hidden="true">{ab}</span>'


def team_cell(ab, color, name, sub, href=None):
    nm = f'<a class="r10-cell-link" href="{href}">{name}</a>' if href else f'<span>{name}</span>'
    return f'<span class="r10-person">{team_tile(ab, color)}<span class="r10-vhist__body">{nm}<span class="r10-vhist__when">{sub}</span></span></span>'


def svc_list(rows):
    tone = {'ok': 'var(--success)', 'warn': 'var(--warning)', 'down': 'var(--destructive)', 'off': 'var(--faint)'}
    def mk(slug):
        return mark(14) if slug == 'floor' else logo(slug, 14) if slug in BRANDS else I(slug, 14)
    return '<ul class="r10-svc">' + ''.join(
        f'<li><span class="fl-dot" style="background:{tone[s]}" aria-hidden="true"></span><span class="r10-svc__mark">{mk(slug)}</span><span class="r10-svc__name">{n}</span>'
        f'<span class="r10-svc__note">{note}</span></li>' for n, s, note, slug in rows) + '</ul>'


def checks(rows):
    return '<ul class="r10-checks">' + ''.join(
        f'<li>{chip_icon(ic, tone)}<div><b>{title}</b><span>{sub}</span></div>{act}</li>' for ic, tone, title, sub, act in rows) + '</ul>'


def bar(pct, tone=''):
    color = {'warning': 'var(--warning)', 'danger': 'var(--destructive)'}.get(tone, 'var(--brand)')
    return f'<span class="r10-bar" aria-hidden="true"><i style="width:{pct}%;background:{color}"></i></span>'


def needs_card(rows, hid, link_label='', href='#'):
    lnk = f'<a class="r10-link type-caption" href="{href}">{link_label}</a>' if link_label else ''
    return (f'<section class="fl-card" aria-labelledby="{hid}"><div class="fl-card__header"><h2 class="fl-card__title" id="{hid}">Needs you'
            f'<span class="r10-count">{len(rows)}</span></h2>{lnk}</div>{"".join(rows)}</section>')


TEAMS = [  # ab, color, name, slug, plan, members, projects, devices, month, status
    ('GE', 'var(--project-orange)', 'Gridline Energy', 'gridline', 'Paid', '4', '2', '1,120', '$52.43', ('Active', 'success')),
    ('LT', 'var(--info)', 'Lahore Transit', 'lahore-transit', 'Paid', '7', '3', '214', '$50.96', ('Near its limit', 'warning')),
    ('CW', 'var(--success)', 'Clifton Works', 'clifton-works', 'Paid', '5', '2', '130', '$11.10', ('Active', 'success')),
    ('IA', 'var(--warning)', 'Indus Agro', 'indus-agro', 'Paid', '3', '1', '96', '$7.40', ('Past due', 'danger')),
    ('RS', 'var(--destructive)', 'Ravi Solar', 'ravi-solar', 'Paid', '2', '1', '48', '$5.00', ('Past due', 'danger')),
    ('Y', 'var(--brand)', 'Yarrel', 'yarrel', 'Floor’s own', '3', '2', '312', '—', ('Floor’s team', 'neutral')),
    ('QF', 'var(--faint)', 'Quick Fleet', 'quick-fleet', 'Free', '1', '1', '12', '$0', ('Suspended', 'neutral')),
    ('TH', 'var(--faint)', 'Tahir Home', 'tahir-home', 'Free', '1', '1', '3', '$0', ('Active', 'success')),
]

# Calls into Floor per day, the last 30 days (thousands).
CALLS = [118, 121, 119, 124, 131, 128, 122, 117, 126, 133, 138, 135, 129, 127, 136, 141, 144, 139, 137, 146,
         151, 149, 143, 140, 152, 158, 161, 157, 154, 163]
# CPU per 30 minutes, the last 24 hours (%).
CPU = [31, 30, 29, 33, 35, 34, 30, 28, 27, 26, 25, 41, 78, 81, 62, 33, 29, 27, 26, 28, 31, 36, 40, 44, 46, 45, 43, 47,
       49, 46, 44, 42, 45, 48, 51, 47, 43, 41, 39, 42, 44, 40, 38, 37, 39, 41, 38, 38, 38]
MRR = [0, 0, 6, 13, 21, 31, 44, 60, 79, 101, 138, 162]
# Usage past the allowance as a share of each Paid team's spend limit.
LIMITS = {'Gridline Energy': (24, '$200'), 'Lahore Transit': (92, '$50'), 'Clifton Works': (6, '$100'), 'Indus Agro': (5, '$50'), 'Ravi Solar': (0, '$50')}


def board_admin_home(t):
    head = page_head('Overview', 'Floor on app.usefloor.dev today: the server, who wants in, the teams on it, and the money.',
                     btn('Status page', 'secondary', ic='arrow-up-right'))
    needs = needs_card([
        need('inbox', 'warning', '6 people are waiting for early access', 'The oldest asked 3 days ago.', 'Review', t.link('R10-AdminEarly')),
        need('hard-drive', 'danger', 'The disk will be full in about 5 weeks', '52 of 80 GB, growing 0.8 GB a day, mostly the database and logs.', 'Look', t.link('R10-AdminResources')),
        need('credit-card', 'danger', '2 payments failed', 'Indus Agro and Ravi Solar · Paddle tries again on 19 Dec', 'Billing', t.link('R10-AdminBilling')),
        need('globe', '', 'monitor.ravisolar.pk stopped pointing at Floor', 'A customer domain · since yesterday 21:10', 'Domains'),
    ], 'ah-needs')
    stats = strip([('Server', 'Healthy', '', 'CPU 38% · memory 36%', '', t.link('R10-AdminResources')),
                   ('Teams', '23', '', '9 on Paid · 4 new this month', '', t.link('R10-AdminTeams')),
                   ('People', '61', '', '48 active this week', '', t.link('R10-AdminUsers')),
                   ('December so far', '$162', '', '+$24 on November', 'success', t.link('R10-AdminBilling'))], n=4)
    xl = [(0, '18 Nov'), (33, '28 Nov'), (66, '8 Dec'), (100, 'Today')]
    chart = area_chart('ahc', CALLS, 100, 180, [100, 120, 140, 160, 180], xlabels=xl, cursor=(29, 'Today', '163k calls'), h=150)
    chart_card = card('Calls into Floor', chart, desc='Every team’s API, realtime and device traffic, per day.',
                      end=segmented('Show', ['Calls', 'Sign-ups', 'Revenue'], 'Calls'))
    rows = [[team_cell(ab, c, n, plan, t.link('R10-AdminTeam') if n == 'Lahore Transit' else '#'), dev, month, badge(*st)]
            for ab, c, n, s, plan, mem, proj, dev, month, st in TEAMS[:5]]
    top = card('Biggest teams this month', table([('Team', '44%', ''), ('Devices', '16%', 'fl-right'), ('Bill so far', '18%', 'fl-right'), ('', '22%', 'fl-right')], rows),
               end=f'<a class="r10-link type-caption" href="{t.link("R10-AdminTeams")}">All teams</a>', flush=True)
    main = f'{head}{needs}{stats}{chart_card}{top}'
    machine = props_stack([('Machine', brand_cell('aws', 'AWS EC2 · t4g.large · Mumbai')), ('Floor', mono('0.1.2')), ('Running for', '21 days, since 26 Nov')])
    services = svc_list([('floord', 'ok', 'API, realtime, MQTT', 'floor'), ('PostgreSQL', 'ok', '84 databases', 'postgresql'), ('Valkey', 'ok', 'Cache and queues', 'valkey'),
                         ('Amazon S3', 'ok', 'Files · 38 GB', 'aws'), ('MediaMTX', 'ok', '7 cameras live', 'mediamtx'), ('Email relay', 'ok', '1,204 today', 'mail'),
                         ('Backups', 'ok', 'Last at 02:00', 'archive'), ('VictoriaMetrics', 'ok', 'Metrics and logs', 'victoriametrics')])
    act = ''.join(f'<li><i style="--c:{c}"></i><div class="r10-events__text"><b>{a}</b><span>{b}</span></div></li>' for c, a, b in
                  [('var(--success)', 'Omer Butt asked for early access', 'Parkly · 40 min ago'),
                   ('var(--success)', 'Clifton Works raised its spend limit', 'From $50 to $100 · 2 h ago'),
                   ('var(--destructive)', 'Ravi Solar’s payment failed', 'Card expired · 5 h ago'),
                   ('var(--faint)', 'You approved Saad Tahir', 'Yesterday')])
    rail = (rail_section('This server', machine, f'<a class="r10-link type-caption" href="{t.link("R10-AdminResources")}">Resources</a>') +
            rail_section('Services', services) + rail_section('Latest', f'<ul class="r10-events">{act}</ul>'))
    return admin_board(t, 'Overview', ('Admin', 'Overview'), with_rail(main, rail, 'The server and what happened'))


def board_admin_resources(t):
    head = page_head('Resources', 'The machine Floor runs on, its services, and what each team’s functions take.',
                     segmented('Time', ['1 h', '24 h', '7 d', '30 d'], '24 h'))
    stats = strip([('CPU', '38', '%', 'Peak 81% at 02:00, backups', '', None), ('Memory', '2.9', 'GB of 8', '36% · functions 0.8 GB', '', None),
                   ('Disk', '52', 'GB of 80', 'Full in about 5 weeks', 'danger', None), ('Data out', '312', 'GB', 'This month · 4 TB included', '', None)], n=4)
    xl = [(0, '23:30'), (25, '05:30'), (50, '11:30'), (75, '17:30'), (100, 'Now')]
    chart = area_chart('arc', CPU, 0, 100, [0, 25, 50, 75, 100], limit=80, limit_label='Alert at 80%', xlabels=xl, cursor=(13, '02:00', '81% · backups'), h=170)
    chart_card = card('CPU', chart, desc='Across both cores, every 30 minutes.', end=segmented('Show', ['CPU', 'Memory', 'Disk', 'Data out'], 'CPU'))
    def svc(slug, name, what):
        if slug == 'floor':
            mark_ = f'<span class="r10-logotile">{mark(16)}</span>'
        elif slug and slug.startswith('ic:'):
            mark_ = f'<span class="r10-logotile">{I(slug[3:], 15)}</span>'
        else:
            mark_ = logo_tile(slug, 16)
        return f'<span class="r10-person">{mark_}<span class="r10-vhist__body"><span>{name}</span><span class="r10-vhist__when">{what}</span></span></span>'
    ok = badge('Running', 'success')
    srows = [[svc('floor', 'floord', 'API, sign-in, realtime, MQTT, deploys'), ok, '14%', '1.1 GB', mono('0.1.2')],
             [svc('postgresql', 'PostgreSQL', 'Every project’s database'), ok, '6%', '640 MB', muted('84 databases')],
             [svc('valkey', 'Valkey', 'Cache, queues, rate limits'), ok, '1%', '96 MB', muted('12k keys')],
             [svc('aws', 'Amazon S3', 'Files, recordings and backups'), badge('Reachable', 'success'), '—', '—', muted('38 GB stored')],
             [svc('mediamtx', 'MediaMTX', 'Camera streams'), ok, '5%', '120 MB', muted('7 cameras live')],
             [svc('victoriametrics', 'VictoriaMetrics', 'Metrics and logs'), ok, '3%', '240 MB', muted('14 days kept')],
             [svc('cloudflareworkers', 'Functions', 'workerd, every team’s functions'), ok, '7%', '790 MB', muted('128 MB isolates')],
             [svc('ic:archive', 'Backups', 'pgBackRest to S3, every night at 02:00'), badge('Last one OK', 'success'), '—', '—', muted('1.8 GB')]]
    services = table([('Service', '40%', ''), ('Status', '15%', ''), ('CPU', '10%', 'fl-right'), ('Memory', '13%', 'fl-right'), ('', '22%', 'fl-right')], srows)
    urows = [[team_cell('LT', 'var(--info)', 'Lahore Transit', '3 projects', t.link('R10-AdminTeam')), f'<span class="r10-barcell">{bar(100)}<span>96M ms</span></span>', '22.4M', '1.4 GB', '6.4 GB'],
             [team_cell('GE', 'var(--project-orange)', 'Gridline Energy', '2 projects'), f'<span class="r10-barcell">{bar(40)}<span>38M ms</span></span>', '8.2M', '3.1 GB', '9.8 GB'],
             [team_cell('Y', 'var(--brand)', 'Yarrel', '2 projects'), f'<span class="r10-barcell">{bar(36)}<span>35M ms</span></span>', '4.6M', '2.2 GB', '14 GB'],
             [team_cell('CW', 'var(--success)', 'Clifton Works', '2 projects'), f'<span class="r10-barcell">{bar(20)}<span>19M ms</span></span>', '3.1M', '0.8 GB', '3.2 GB'],
             [team_cell('IA', 'var(--warning)', 'Indus Agro', '1 project'), f'<span class="r10-barcell">{bar(8)}<span>8M ms</span></span>', '1.2M', '0.6 GB', '1.1 GB']]
    users = table([('Team', '30%', ''), ('Function CPU', '28%', ''), ('Calls', '14%', 'fl-right'), ('Database', '13%', 'fl-right'), ('Files', '15%', 'fl-right')], urows)
    main = (f'{head}{stats}{chart_card}{card("Services", services, desc="Everything on the machine, and what each one does for teams.", flush=True)}'
            f'{card("Who uses it", users, desc="Each team’s functions, database and files this month. Their limits are on the team’s page.", flush=True)}')
    machine = props_stack([('Provider', brand_cell('aws', 'AWS EC2 · Mumbai')), ('Size', 't4g.large · 2 vCPU · 8 GB · 80 GB disk'), ('Costs', '$40 a month · on AWS credits'),
                           ('Running for', '21 days'), ('Address', mono('13.•••.•••.42'))])
    alerts = props_stack([('CPU', 'Over 80% for 10 minutes'), ('Memory', 'Over 90%'), ('Disk', 'Over 85%, or full within 30 days'),
                          ('A service', 'Down for 1 minute'), ('Who hears', 'Every super user, by email')])
    limits = props_stack([('Free', 'Hard caps, 2 projects'), ('Paid', 'Their spend limit, $50 by default'), ('On top', 'Caps you set on a team’s page')])
    rail = (rail_section('Machine', machine) + rail_section('Alerts', alerts, '<a class="r10-link type-caption" href="#">Change</a>') +
            rail_section('Team limits', limits + '<p class="type-caption fl-muted" style="margin:8px 0 0">Your caps keep one team from taking the whole machine.</p>'))
    return admin_board(t, 'Resources', ('Admin', 'Resources'), with_rail(main, rail, 'The machine and alerts'))


def board_admin_usage(t):
    head = page_head('Usage', 'What all teams used in December, added up. A team’s page shows its own numbers and bill.',
                     f'{select("Month", "December 2026", "170px")}{btn("Export", "secondary", ic="download")}')
    s1 = strip([('Active devices', '1,935', '', '+11% on November', '', None), ('Device messages', '41.2', 'M', 'MQTT and HTTP, in and out', '', None),
                ('Database', '9.6', 'GB', 'In 84 project databases', '', None), ('Files', '38', 'GB', 'Plus 194 GB of recordings', '', None)], n=4)
    s2 = strip([('Data out', '312', 'GB', 'Sites, apps, files, streams', '', None), ('Monthly active users', '3,410', '', 'Signed in to teams’ apps', '', None),
                ('Function calls', '58.6', 'M', '412M CPU ms', '', None), ('Texts and WhatsApp', '2,538', '', 'Billed at cost + 10%', '', None)], n=4)
    rows = []
    for ab, c, n, s, plan, mem, proj, dev, month, st in TEAMS[:6]:
        extra = {'Lahore Transit': '$45.96', 'Gridline Energy': '$47.43', 'Clifton Works': '$6.10', 'Indus Agro': '$2.40'}.get(n, '—')
        msgs = {'Lahore Transit': '21.6 M', 'Gridline Energy': '12.9 M', 'Clifton Works': '2.4 M', 'Indus Agro': '1.1 M', 'Ravi Solar': '0.4 M', 'Yarrel': '2.8 M'}[n]
        db = {'Lahore Transit': '22.4 M', 'Gridline Energy': '8.2 M', 'Clifton Works': '3.1 M', 'Indus Agro': '1.2 M', 'Ravi Solar': '0.3 M', 'Yarrel': '4.6 M'}[n]
        out = {'Lahore Transit': '124 GB', 'Gridline Energy': '41 GB', 'Clifton Works': '22 GB', 'Indus Agro': '6 GB', 'Ravi Solar': '2 GB', 'Yarrel': '24 GB'}[n]
        rows.append([team_cell(ab, c, n, plan, t.link('R10-AdminTeam') if n == 'Lahore Transit' else '#'), dev, msgs, db, out,
                     muted(extra) if extra == '—' else extra, month])
    tbl = table([('Team', '25%', ''), ('Devices', '11%', 'fl-right'), ('Messages', '12%', 'fl-right'), ('Calls', '11%', 'fl-right'),
                 ('Data out', '11%', 'fl-right'), ('Past allowance', '14%', 'fl-right'), ('Bill so far', '16%', 'fl-right')], rows)
    bar_ = toolbar(search_box('Search teams', '240px'), select('Plan', 'Every plan', '140px'), end=select('Sort', 'Biggest bill first', '180px'))
    main = (f'{head}{s1}{s2}<section class="fl-card fl-card--flush" style="overflow:hidden" aria-label="By team">'
            f'<div class="fl-card__header"><div><h2 class="fl-card__title">By team</h2><p class="fl-card__desc">Past allowance is usage beyond what the $5 includes. It all counts toward the team’s spend limit; the $5 base doesn’t.</p></div></div>'
            f'{bar_}{tbl}{pager("6 of 23 teams", 23)}</section>')
    costs = props_stack([('Server', brand_cell('aws', 'AWS EC2 · $40.00')), ('Data out', brand_cell('aws', 'AWS · $34.00')),
                         ('Text messages', brand_cell('twilio', 'Twilio · $38.20')),
                         ('WhatsApp', brand_cell('whatsapp', 'Meta · $11.40')), ('Payments', brand_cell('paddle', 'Paddle · about $13')),
                         ('In all', '<b>about $137</b>, $74 of it on AWS credits')])
    money = props_stack([('Bases', '$45'), ('Usage past allowances', '$117'), ('Costs', '−$137'), ('Left', '<b>$25</b>, or $99 while credits last')])
    rail = (rail_section('What Floor paid others', costs + '<p class="type-caption fl-muted" style="margin:8px 0 0">Texts and WhatsApp go on teams’ bills at cost plus 10%.</p>') +
            rail_section('December so far', money))
    return admin_board(t, 'Usage', ('Admin', 'Usage'), with_rail(main, rail, 'Costs and money'))


def board_admin_billing(t):
    head = page_head('Billing', 'A $5 base and usage, paid through Paddle. Floor meters the usage; Paddle is the seller, so it charges tax and sends receipts.',
                     f'{btn("Plans and prices", "secondary", ic="sliders-horizontal")}{btn("Open Paddle", "secondary", lg="paddle", end=I("arrow-up-right", 14))}')
    stats = strip([('December so far', '$162', '', '+$24 on November', 'success', None), ('Bases', '$45', '', '9 Paid teams at $5', '', None),
                   ('Usage', '$117', '', 'Past the allowances', '', None), ('Past due', '$11.80', '', '2 teams · Free caps 28 Dec', 'danger', None)], n=4)
    xl = [(0, 'Jan'), (27, 'Apr'), (54.5, 'Jul'), (82, 'Oct'), (100, 'Dec')]
    chart = area_chart('abc', MRR, 0, 200, [0, 50, 100, 150, 200], xlabels=xl, cursor=(11, 'December', '$162 so far'), h=150)
    chart_card = card('Revenue by month', chart, desc='Bases and usage together. December is so far.',
                      end=segmented('Show', ['Revenue', 'Teams', 'Churn'], 'Revenue'))
    failed = needs_card([
        need('credit-card', 'danger', 'Indus Agro · $6.80', 'Card declined on 15 Dec · Paddle tries again on 19 Dec · Free caps from 29 Dec', 'Email owner'),
        need('credit-card', 'danger', 'Ravi Solar · $5.00', 'Card expired on 14 Dec · Free caps from 28 Dec unless they update it', 'Email owner'),
    ], 'ab-failed')
    def inv(no, team, what, amt, st, when):
        tone = {'Paid': 'success', 'Failed': 'danger', 'Refunded': 'neutral', 'Due': 'info'}[st]
        return [cell2(team, mono(no)), muted(what), amt, badge(st, tone), muted(when)]
    rows = [inv('txn_01jf…8q2', 'Gridline Energy', 'Base and usage', '$63.20', 'Paid', '17 Dec'),
            inv('txn_01jf…3kd', 'Indus Agro', 'Base and usage', '$6.80', 'Failed', '15 Dec'),
            inv('txn_01jf…7m1', 'Ravi Solar', 'Base', '$5.00', 'Failed', '14 Dec'),
            inv('txn_01je…a9f', 'Clifton Works', 'Base and usage', '$11.30', 'Paid', '9 Dec'),
            inv('txn_01je…c40', 'Lahore Transit', 'Base and usage', '$40.40', 'Paid', '2 Dec'),
            inv('txn_01jd…e52', 'Quick Fleet', 'Base, refunded on request', '$5.00', 'Refunded', '24 Nov')]
    invoices = card('Invoices', table([('Team', '30%', ''), ('For', '30%', ''), ('Amount', '13%', 'fl-right'), ('', '13%', ''), ('Date', '14%', 'fl-right')], rows),
                    end=select('Status', 'Every status', '150px'), flush=True)
    main = f'{head}{stats}{failed}{chart_card}{invoices}'
    plans = props_stack([('Free', '14 teams · hard caps, no card'), ('Paid', '9 teams · $5 a month, then usage'), ('Volume', 'None yet · $500+ a month, 20% off'),
                         ('Enterprise', 'None yet · own cell, from $2,500')])
    rates = props_stack([('Function calls', '$0.30 per 1M'), ('Function CPU', '$0.02 per 1M ms'), ('Active device', '$0.03 a month'),
                         ('Device messages', '$0.10 per 1M'), ('Data out', '$0.12 a GB, file downloads too'), ('Dedicated database', 'From $140 · none yet')])
    rules = props_stack([('Spend limit', '$50 by default · 7 of 9 kept it'), ('Emails', 'At 50%, 80% and 100%'), ('Past the limit', '7 days of grace, then slowed'),
                         ('Failed payment', '14 days, then Free caps'), ('Nothing deleted', 'For 90 days')])
    rail = (rail_section('Plans', plans) +
            rail_section('Main rates', rates + '<p class="type-caption fl-muted" style="margin:8px 0 0">Past each allowance. The rest are under Plans and prices.</p>') +
            rail_section('Rules', rules, '<a class="r10-link type-caption" href="#">Change</a>'))
    return admin_board(t, 'Billing', ('Admin', 'Billing'), with_rail(main, rail, 'Plans and rules'))


EARLY = [('HQ', 'Hamza Qureshi', 'hamza@gridline.pk', 'Gridline Energy', '500 to 2,000', 'Prepaid smart meters for housing societies', '14 Dec'),
         ('NA', 'Nida Aslam', 'nida@aquasense.pk', 'AquaSense', '100 to 500', 'Water tank levels for apartment blocks', '15 Dec'),
         ('FK', 'Faisal Khan', 'faisal@coldchain.pk', 'ColdChain Logistics', 'Under 100', 'Temperature in refrigerated trucks', '16 Dec'),
         ('MR', 'Mariam Riaz', 'mariam@punjabgreen.pk', 'Punjab Greenhouses', 'Not sure yet', 'Soil and climate sensors in tunnels', '16 Dec'),
         ('OB', 'Omer Butt', 'omer@parkly.pk', 'Parkly', '100 to 500', 'Parking bay sensors for malls', 'Today'),
         ('AZ', 'Aliya Zaidi', 'aliya@zaidi.dev', 'Just me', 'Under 100', 'Learning, a home weather station', 'Today')]


def board_admin_early(t):
    head = page_head('Early access', '6 waiting; the oldest asked 3 days ago. 31 approved, 4 declined.',
                     btn('Add someone', 'secondary', ic='user-plus'))
    rows = []
    for av, n, e, co, dev, what, when in EARLY:
        nm = f'<a class="r10-cell-link" href="{t.link("R10-AdminRequest")}">{n}</a>' if n == 'Hamza Qureshi' else f'<span>{n}</span>'
        who = f'<span class="r10-person"><span class="fl-avatar fl-avatar--sm">{av}</span><span class="r10-vhist__body">{nm}<span class="r10-vhist__when">{e}</span></span></span>'
        acts = (f'<span class="r10-actions" style="justify-content:flex-end">{btn("Approve", "secondary", "sm", ic="check")}'
                f'<button type="button" class="r10-iconbtn" aria-label="Decline {n}">{I("x", 15)}</button></span>')
        rows.append([who, cell2(co, dev), f'<span class="r10-trunc fl-muted">{what}</span>', muted(when), acts])
    tbl = table([('Person', '27%', ''), ('Company and devices', '21%', ''), ('Building', '22%', ''), ('Asked', '10%', ''), ('', '20%', 'fl-right')], rows)
    bar_ = toolbar(segmented('Show', ['Waiting', 'Approved', 'Declined', 'All'], 'Waiting'), search_box('Search name, email or company', '260px'), end=muted('Oldest first'))
    main = (f'{head}<section class="fl-card fl-card--flush" style="overflow:hidden" aria-label="Requests">{bar_}{tbl}'
            f'<div class="r10-cardfoot"><span class="type-caption fl-muted">Approving emails them a link to make their team. It works for 7 days.</span></div></section>')
    modes = (f'<div class="r10-radios">{radio_card("Early access", "Anyone can ask. Nobody gets in until one of you approves.", on=True, name="mode")}'
             f'{radio_card("Closed", "The form says Floor isn’t taking new people.", name="mode")}'
             f'{radio_card("Open", "Everyone who asks is approved at once.", name="mode")}</div>')
    funnel = props_stack([('Asked', '41'), ('Approved', '31'), ('Made a team', '27'), ('Deployed something', '19')])
    rail = (rail_section('Who can sign up', modes) + rail_section('Last 30 days', funnel) +
            rail_section('The approval email', '<p class="type-caption fl-muted" style="margin:0 0 8px">If email isn’t set up, you get the link to send yourself.</p>'
                         '<a class="r10-link type-caption" href="#">Edit the email</a>'))
    return admin_board(t, 'Early access', ('Admin', 'Early access'), with_rail(main, rail, 'Sign-up settings'))


def board_admin_request(t):
    head = page_head('Hamza Qureshi', 'hamza@gridline.pk · asked 14 Dec at 21:40 from the landing page',
                     f'{btn("Decline", "secondary", ic="x")}{btn("Approve", "primary", ic="check")}')
    told = (props([('Company', 'Gridline Energy'), ('Devices', '500 to 2,000'), ('Heard from', 'A friend at Lahore Transit')]) +
            '<div class="r10-told"><span class="r10-consent__label">What they’re building</span><p>Prepaid smart electricity meters for housing societies in Lahore. '
            'ESP32 meters send a reading every 15 minutes over MQTT, and residents top up from an app.</p></div>')
    look = checks([('circle-check', 'success', 'No Floor account uses this email', 'hamza@gridline.pk is new.', ''),
                   ('users', 'info', 'Gridline Energy is already on Floor', 'Bilal Awan, approved 2 Dec, owns it. Hamza can join it instead of making a second team.', ''),
                   ('triangle-alert', 'warning', 'More devices than Free allows', 'Free stops at 50 active devices. Gridline Energy is on Paid, so joining it covers this.', '')])
    approve = (f'<div class="r10-radios">{radio_card("Join Gridline Energy", "Bilal gets an email to say Hamza joined, as a developer.", on=True, name="into")}'
               f'{radio_card("Make a team of their own", "On Free until they add a card.", name="into")}</div>'
               f'<label class="fl-label" style="margin-top:14px;font-size:13.5px">Note in the email <span class="fl-muted">(optional)</span></label>'
               f'<textarea class="fl-textarea" rows="2" style="font-family:inherit" placeholder="Welcome! Bilal has already set up your meters project."></textarea>'
               f'<p class="type-caption fl-muted" style="margin:8px 0 0">Floor emails them a link that works for 7 days.</p>')
    main = f'{head}{card("What they told us", told)}{card("Before you approve", look, flush=True)}{card("Approve into", approve)}'
    req = props_stack([('Status', badge('Waiting', 'warning')), ('Asked', '14 Dec, 21:40'), ('From', 'Lahore, Pakistan'), ('Waiting for', '3 days')])
    steps = ''.join(f'<li><i style="--c:var(--faint)"></i><div class="r10-events__text"><b>{a}</b><span>{b}</span></div></li>' for a, b in
                    [('Approved', 'By you'), ('Email with the link', 'Sent at once'), ('Opened the link', 'Within 7 days'),
                     ('In a team', 'Gridline Energy or their own'), ('First deploy', 'Shows on Overview')])
    rail = rail_section('Request', req) + rail_section('After you approve', f'<ul class="r10-events">{steps}</ul>')
    return admin_board(t, 'Early access', ('Admin', 'Early access', 'Hamza Qureshi'), with_rail(main, rail, 'Request'))


PEOPLE = [('AH', 'Ahmed Hassan', 'ahmed@lahoretransit.pk', 'Lahore Transit · Owner', True, 'Early access · 2 Nov', '12 min ago', 'Active'),
          ('MZ', 'Maryam Zafar', 'maryam@lahoretransit.pk', 'Lahore Transit · Developer', True, 'Invited · 4 Nov', '1 h ago', 'Active'),
          ('BA', 'Bilal Awan', 'bilal@gridline.pk', 'Gridline Energy · Owner', False, 'Early access · 2 Dec', '2 h ago', 'Active'),
          ('IJ', 'Imran Javed', 'imran@indusagro.pk', 'Indus Agro · Owner', False, 'Early access · 9 Nov', 'Yesterday', 'Active'),
          ('RS', 'Rabia Sheikh', 'rabia@ravisolar.pk', 'Ravi Solar · Owner', True, 'Early access · 20 Nov', '3 days ago', 'Active'),
          ('TK', 'Talha Kazmi', 'talha@cliftonworks.pk', 'Clifton Works · Developer', False, 'Invited · 28 Nov', 'Not yet', 'Invited'),
          ('DM', 'Danish Mirza', 'danish@quickfleet.pk', 'Quick Fleet · Owner', False, 'Early access · 18 Nov', '2 Dec', 'Suspended')]


def board_admin_users(t):
    head = page_head('People', 'Everyone with a Floor account. Super users sign in on their own and aren’t listed here.',
                     f'{btn("Export", "secondary", ic="download")}{btn("Add a person", "primary", ic="user-plus")}')
    stats = strip([('People', '61', '', '+9 this month', '', None), ('Active this week', '48', '', '79% of everyone', '', None),
                   ('Two-step sign-in', '22', '', '36% · owners first', 'warning', None), ('Suspended', '1', '', 'Since 2 Dec', '', None)], n=4)
    tone = {'Active': 'success', 'Invited': 'info', 'Suspended': 'neutral'}
    rows = []
    for av, n, e, team, two, joined, last, st in PEOPLE:
        nm = f'<a class="r10-cell-link" href="{t.link("R10-AdminUser")}">{n}</a>' if n == 'Ahmed Hassan' else f'<span>{n}</span>'
        who = f'<span class="r10-person"><span class="fl-avatar fl-avatar--sm">{av}</span><span class="r10-vhist__body">{nm}<span class="r10-vhist__when">{e}</span></span></span>'
        rows.append([who, team, badge('On', 'success') if two else muted('Off'), muted(joined), muted(last), badge(st, tone[st]),
                     f'<button type="button" class="r10-iconbtn" aria-label="Actions for {n}">{I("ellipsis", 15)}</button>'])
    tbl = table([('Person', '27%', ''), ('Team and role', '22%', ''), ('Two-step', '9%', ''), ('Joined', '15%', ''), ('Last active', '11%', ''), ('Status', '10%', ''), ('', '6%', 'fl-right')], rows)
    bar_ = toolbar(search_box('Search name or email', '260px'), select('Team', 'Every team', '150px'), select('Status', 'Every status', '150px'), end=muted('61 people'))
    main = f'{head}{stats}<section class="fl-card fl-card--flush" style="overflow:hidden" aria-label="People">{bar_}{tbl}{pager("7 of 61, latest active first", 61)}</section>'
    how = props_stack([('From early access', '31'), ('Invited by their team', '26'), ('Added by a super user', '4')])
    today = props_stack([('Signed in', '212'), ('Wrong password or code', '9'), ('Locked out', '0')])
    rail = rail_section('How they joined', how) + rail_section('Sign-ins today', today)
    return admin_board(t, 'People', ('Admin', 'People'), with_rail(main, rail, 'Joins and sign-ins'))


def board_admin_user(t):
    head = page_head('Ahmed Hassan', 'ahmed@lahoretransit.pk · joined 2 Nov from early access · owner of Lahore Transit',
                     f'{btn("Sign out everywhere", "secondary", ic="log-out")}{btn("Suspend", "danger-outline", ic="ban")}')
    stats = strip([('Teams', '1', '', 'Owner', '', None), ('Projects they can reach', '3', '', 'All in Lahore Transit', '', None),
                   ('Last active', '12', 'min ago', 'Lahore · Chrome on a Mac', '', None), ('Sign-ins', '41', '', 'Last 30 days · 2 failed', '', None)], n=4)
    teams = table([('Team', '40%', ''), ('Role', '20%', ''), ('Since', '20%', ''), ('Projects', '20%', 'fl-right')],
                  [[team_cell('LT', 'var(--info)', 'Lahore Transit', 'Paid', t.link('R10-AdminTeam')), 'Owner', muted('2 Nov'), '3']])
    def res(r):
        return badge(r, {'Signed in': 'success', 'Wrong code': 'danger'}[r])
    sign = table([('When', '18%', ''), ('How', '24%', ''), ('Where', '22%', ''), ('Device', '22%', ''), ('', '14%', '')],
                 [[muted('Today 22:58'), 'Password and code', 'Lahore, PK', 'Chrome on a Mac', res('Signed in')],
                  [muted('Today 09:12'), 'Floor CLI', 'Lahore, PK', 'floor 0.1.2 on Linux', res('Signed in')],
                  [muted('Yesterday 18:40'), 'Password and code', 'Lahore, PK', 'Safari on an iPhone', res('Wrong code')],
                  [muted('Yesterday 18:41'), 'Password and code', 'Lahore, PK', 'Safari on an iPhone', res('Signed in')]])
    main = f'{head}{stats}{card("Teams", teams, flush=True)}{card("Sign-ins", sign, desc="Floor keeps 90 days.", flush=True)}'
    acct = props_stack([('Email', f'Verified {I("badge-check", 13, style="color:var(--success);vertical-align:-2px")}'), ('Two-step', 'On, with an authenticator app'),
                        ('Password', 'Changed 12 Nov'), ('AI tools and tokens', '2 AI tools · 1 token')])
    support = ('<p class="type-caption fl-muted" style="margin:0 0 10px">You can’t open Lahore Transit’s projects from here. Ask for support access and the team decides.</p>'
               + btn('Ask for support access', 'secondary', 'sm', ic='life-buoy'))
    danger = ('<p class="type-caption fl-muted" style="margin:0 0 10px">Only if they ask. Their team stays with its other owners, or closes if they’re the last.</p>'
              + btn('Delete account', 'danger-outline', 'sm', ic='trash-2'))
    rail = rail_section('Account', acct) + rail_section('Support', support) + rail_section('Delete', danger)
    return admin_board(t, 'People', ('Admin', 'People', 'Ahmed Hassan'), with_rail(main, rail, 'Account and support'))


def board_admin_teams(t):
    head = page_head('Teams', 'Every customer team, with totals. Their projects stay theirs: looking inside needs support access they grant.',
                     btn('Export', 'secondary', ic='download'))
    stats = strip([('Teams', '23', '', '4 new this month', '', None), ('On Paid', '9', '', '$162 in December so far', '', None),
                   ('On Free', '14', '', 'Hard caps, no card', '', None), ('Need a look', '3', '', '2 past due · 1 near its limit', 'danger', None)], n=4)
    rows = []
    plan_tone = {'Paid': 'info', 'Volume': 'success', 'Free': 'neutral', 'Floor’s own': 'neutral'}
    def lim(n, plan):
        if n not in LIMITS:
            return muted('Free caps' if plan == 'Free' else 'None')
        p, cap = LIMITS[n]
        return f'<span class="r10-barcell">{bar(max(p, 2), "warning" if p >= 80 else "")}<span style="flex-basis:84px">{p}% of {cap}</span></span>'
    for ab, c, n, s, plan, mem, proj, dev, month, st in TEAMS:
        rows.append([team_cell(ab, c, n, s, t.link('R10-AdminTeam') if n == 'Lahore Transit' else '#'), badge(plan, plan_tone[plan]), mem, proj, dev,
                     muted(month) if month in ('—', '$0') else month, lim(n, plan), badge(*st)])
    tbl = table([('Team', '23%', ''), ('Plan', '10%', ''), ('People', '7%', 'fl-right'), ('Projects', '8%', 'fl-right'), ('Devices', '8%', 'fl-right'),
                 ('This month', '10%', 'fl-right'), ('Spend limit', '19%', ''), ('', '15%', 'fl-right')], rows)
    bar_ = toolbar(search_box('Search teams', '240px'), select('Plan', 'Every plan', '140px'), select('Status', 'Every status', '150px'), end=select('Sort', 'Biggest bill first', '180px'))
    main = f'{head}{stats}<section class="fl-card fl-card--flush" style="overflow:hidden" aria-label="Teams">{bar_}{tbl}{pager("8 of 23 teams", 23)}</section>'
    words = props_stack([('Spend limit', 'Usage past the allowance, out of the limit the team set'), ('Near its limit', 'Over 80%; Floor emailed the owners'),
                         ('Over its limit', '7 days of grace, then slowed'), ('Past due', 'A payment failed; 14 days, then Free caps'),
                         ('Suspended', 'Stopped by a super user; nothing deleted')])
    rail = rail_section('What the states mean', words) + rail_section('Support access', '<p class="type-caption fl-muted" style="margin:0">1 open now: Clifton Works let you in until 18 Dec, 01:00.</p>')
    return admin_board(t, 'Teams', ('Admin', 'Teams'), with_rail(main, rail, 'States and support'))


def board_admin_team(t):
    title = f'{team_tile("LT", "var(--info)", "lg")}Lahore Transit'
    head = page_head(title, 'Since 2 Nov · owner Ahmed Hassan · Paid, next bill 2 Jan',
                     f'{btn("Ask for support access", "secondary", ic="life-buoy")}<button type="button" class="r10-iconbtn r10-iconbtn--lg" aria-label="More">{I("ellipsis", 16)}</button>')
    stats = strip([('Projects', '3', '', '22.4M function calls', '', None), ('People', '7', '', '2 owners, 5 developers', '', None),
                   ('Active devices', '214', '', '100 in the allowance', '', None), ('This month', '$50.96', '', 'Usage at 92% of its limit', 'warning', None)], n=4)
    def line(what, used, incl, amt):
        return [what, used, muted(incl), amt]
    bill = table([('What', '30%', ''), ('Used', '18%', 'fl-right'), ('Included, then', '32%', 'fl-right'), ('Cost', '20%', 'fl-right')],
                 [line('Paid base', '—', '—', '$5.00'),
                  line('Function calls', '22.4M', '10M · $0.30 per 1M', '$3.72'), line('Function CPU', '96M ms', '30M · $0.02 per 1M ms', '$1.32'),
                  line('Active devices', '214', '100 · $0.03 each', '$3.42'), line('Device messages', '21.6M', '10M · $0.10 per 1M', '$1.16'),
                  line('Realtime messages', '32M', '10M · $0.50 per 1M', '$11.00'), line('KV, queue and cron', '11.8M', '10M · $0.50 per 1M reads', '$0.90'),
                  line('Data out', '124 GB', '10 GB · $0.12 a GB', '$13.68'),
                  line('Cameras live', '768 hours', '$0.002 an hour', '$1.54'), line('Files and recordings', '52.4 GB', '10 GB · $0.025 a GB', '$1.06'),
                  line('Text messages, Twilio', '412', 'Twilio’s price + 10%', '$8.16'),
                  line('Database, sign-ins, logs', 'In the allowance', '—', muted('$0.00'))])
    bill_card = card('This month’s bill', bill, desc='So far, from 2 Dec. Paddle charges it on 2 Jan. Usage is $45.96 of it; the $5 base doesn’t count toward the limit.',
                     foot=f'<span class="type-caption fl-muted">Total so far</span><span class="r10-grow"></span><b>$50.96</b>', flush=True)
    prow = [[cell2('Bus Tracker', mono('bt')), '16.1M', '180', '$31.71', muted('2 h ago')],
            [cell2('Depot Gates', mono('dg')), '1.9M', '34', '$2.41', muted('Yesterday')],
            [cell2('Rider App', mono('ra')), '4.4M', muted('—'), '$11.84', muted('5 Dec')]]
    projects = card('Projects', table([('Project', '28%', ''), ('Function calls', '22%', 'fl-right'), ('Devices', '14%', 'fl-right'), ('This month', '16%', 'fl-right'), ('Last deploy', '20%', 'fl-right')], prow),
                    desc='Names and totals only; the $5 base is the team’s. To look inside, ask for support access.', flush=True)
    limits = ''.join(f'<div class="r10-meter"><div class="r10-meter__row"><span>{k}</span><span>{v}</span></div>'
                     f'<div class="fl-progress{cls}"><span style="width:{p}%"></span></div></div>' for k, v, p, cls in
                     [('Spend limit, set by the team', '$45.96 of $50', 92, ' fl-progress--warning'), ('Database, your cap', '1.4 GB of 10 GB', 14, ''),
                      ('Active devices, your cap', '214 of 1,000', 21, '')])
    limits_card = card('Limits', limits, desc='The team sets its spend limit. Caps are yours, on top.', end=btn('Change caps', 'secondary', 'sm', ic='pencil'))
    main = f'{head}{stats}{bill_card}{projects}{limits_card}'
    billing = props_stack([('Plan', 'Paid since 2 Nov'), ('Spend limit', '$50, the default'), ('Emails sent', '50% on 9 Dec, 80% on 14 Dec'),
                           ('Card', brand_cell('visa', '•••• 4242 · in Paddle')), ('Next bill', '2 Jan · about $60')])
    members = ''.join(f'<div class="r10-person" style="padding:4px 0"><span class="fl-avatar fl-avatar--sm">{a}</span><span class="r10-vhist__body"><span>{n}</span>'
                      f'<span class="r10-vhist__when">{r}</span></span></div>' for a, n, r in
                      [('AH', 'Ahmed Hassan', 'Owner'), ('SN', 'Sana Nadeem', 'Owner'), ('MZ', 'Maryam Zafar', 'Developer')])
    members += '<a class="r10-link type-caption" href="#" style="display:inline-block;margin-top:6px">4 more</a>'
    support = '<p class="type-caption fl-muted" style="margin:0">None now. The last one: 3 Dec, 2 hours, Ali, for a failed deploy of Bus Tracker.</p>'
    rail = (rail_section('Billing', billing, '<a class="r10-link type-caption" href="#">Paddle</a>') + rail_section('People', members) +
            rail_section('Support access', support))
    return admin_board(t, 'Teams', ('Admin', 'Teams', 'Lahore Transit'), with_rail(main, rail, 'Billing and people'))


# ================================================================= 13 Billing and payments (a customer team's console)
LT_TEAM = ('LT', 'var(--info)', 'Lahore Transit', 'Paid')
LT_ME = ('AH', 'Ahmed', 'Owner')
MF_TEAM = ('MF', 'var(--success)', 'Mehran Farms', 'Free')
MF_ME = ('ST', 'Saad', 'Owner')


def team_board(t, current, crumbs_, body, team=LT_TEAM, me=LT_ME):
    return shell(t, team_sidebar(t, current, team, me), panehead(*crumbs_, pill=False) + body,
                 mobile=mobilebar(crumbs_[-1], team[2], band=False))


def meters(rows):
    """rows: (label, value, pct, tone)"""
    return ''.join(f'<div class="r10-meter"><div class="r10-meter__row"><span>{k}</span><span>{v}</span></div>'
                   f'<div class="fl-progress{f" fl-progress--{tone}" if tone else ""}"><span style="width:{p}%"></span></div></div>'
                   for k, v, p, tone in rows)


def callout(icon_name, tone, title, text, actions=''):
    acts = f'<div class="r10-actions" style="margin-top:10px;justify-content:flex-start;flex-wrap:wrap">{actions}</div>' if actions else ''
    return (f'<div class="fl-callout">{chip_icon(icon_name, tone)}<div style="flex:1;min-width:0"><div class="fl-callout__title">{title}</div>'
            f'<div style="font-size:13.5px">{text}</div>{acts}</div></div>')


# Usage past the allowance, added up day by day since 2 Dec (US dollars).
LT_DAYS = [0, 0, 0, 0.9, 3.1, 5.8, 8.6, 11.7, 15.0, 18.6, 22.3, 26.1, 30.2, 34.4, 38.5, 42.4, 45.96]
LT_LINES = [  # what, used, included (pct of it used), past it, cost
    ('Function calls', '22.4M', ('10M', 100), '12.4M', '$3.72'),
    ('Function CPU', '96M ms', ('30M ms', 100), '66M ms', '$1.32'),
    ('Active devices', '214', ('100', 100), '114', '$3.42'),
    ('Device messages', '21.6M', ('10M', 100), '11.6M', '$1.16'),
    ('Realtime messages', '32M', ('10M', 100), '22M', '$11.00'),
    ('KV, queues and cron', '11.8M', ('10M', 100), '1.8M', '$0.90'),
    ('Data out', '124 GB', ('10 GB', 100), '114 GB', '$13.68'),
    ('Files and recordings', '52.4 GB', ('10 GB', 100), '42.4 GB', '$1.06'),
    ('Database', '1.4 GB', ('2 GB', 70), None, '$0.00'),
    ('Sign-ins', '2,140 people', ('50k', 4), None, '$0.00'),
    ('Logs', '3.1 GB', ('5 GB', 62), None, '$0.00'),
    ('Cameras live', '768 hours', None, '768 hours', '$1.54'),
    ('Text messages, Twilio', '412', None, '412', '$8.16'),
]
LT_RATES = {'Function calls': '$0.30 per 1M', 'Function CPU': '$0.02 per 1M ms', 'Active devices': '$0.03 each', 'Device messages': '$0.10 per 1M',
            'Realtime messages': '$0.50 per 1M', 'KV, queues and cron': '$0.50 per 1M reads', 'Data out': '$0.12 a GB',
            'Files and recordings': '$0.025 a GB', 'Database': '$0.25 a GB', 'Sign-ins': '$0.002 a person', 'Logs': '$0.50 a GB',
            'Cameras live': '$0.002 an hour', 'Text messages, Twilio': 'Twilio’s price + 10%'}


def board_team_usage(t):
    head = page_head('Usage', 'What Lahore Transit’s 3 projects used since 2 Dec, against what Paid includes. It starts again on 2 Jan.',
                     f'{select("Period", "2 Dec to 1 Jan", "180px")}{btn("Export CSV", "secondary", ic="download")}')
    stats = strip([('Usage so far', '$45.96', '', '92% of your $50 limit', 'warning', None), ('Function calls', '22.4', 'M', '10M included', '', None),
                   ('Active devices', '214', '', '100 included', '', None), ('Data out', '124', 'GB', '10 GB included', '', None)], n=4)
    xl = [(0, '2 Dec'), (25, '6 Dec'), (50, '10 Dec'), (75, '14 Dec'), (100, 'Today')]
    chart = area_chart('tuc', LT_DAYS, 0, 60, [0, 20, 40, 60], limit=50, limit_label='', xlabels=xl, cursor=(16, 'Today', '$45.96'), h=160)
    chart_card = card('Usage this period', chart, desc='Added up each day; the dashed line is your $50 limit. The first days fit in what Paid includes.',
                      end=segmented('Show', ['Cost', 'Calls', 'Devices', 'Data out'], 'Cost'))
    rows = []
    for what, used, incl, past, cost in LT_LINES:
        if incl:
            lbl, p = incl
            inc = f'<span class="r10-barcell">{bar(p, "warning" if p >= 100 else "")}<span style="flex-basis:64px">{lbl}</span></span>'
        else:
            inc = muted('Not included')
        rows.append([cell2(what, LT_RATES[what]), used, inc, past or muted('—'), cost if cost != '$0.00' else muted(cost)])
    lines = table([('What', '28%', ''), ('Used', '15%', 'fl-right'), ('Included with Paid', '27%', ''), ('Past it', '14%', 'fl-right'), ('Cost', '16%', 'fl-right')], rows)
    lines_card = card('What’s included, and past it', lines, desc='Each team’s projects share one allowance. Past it, every unit has a price.', flush=True,
                      foot=f'<span class="type-caption fl-muted">Usage so far · the $5 base is on Billing</span><span class="r10-grow"></span><b>$45.96</b>')
    prow = [[cell2('Bus Tracker', mono('bt')), '16.1M', '180', '88 GB', '$31.71'],
            [cell2('Depot Gates', mono('dg')), '1.9M', '34', '9 GB', '$2.41'],
            [cell2('Rider App', mono('ra')), '4.4M', muted('—'), '27 GB', '$11.84']]
    projects = card('By project', table([('Project', '32%', ''), ('Calls', '16%', 'fl-right'), ('Devices', '16%', 'fl-right'), ('Data out', '16%', 'fl-right'),
                                          ('Cost', '20%', 'fl-right')], prow), desc='A row opens the project’s own usage in its settings.', flush=True)
    main = f'{head}{stats}{chart_card}{lines_card}{projects}'
    limit = (meters([('Used', '$45.96 of $50', 92, 'warning')]) +
             '<p class="type-caption fl-muted" style="margin:6px 0 10px">At this pace you reach it tomorrow. Nothing slows for 7 days after that.</p>' +
             btn('Change limit', 'secondary', 'sm', ic='pencil', href=t.link('R10-TeamSpendLimit')))
    period = props_stack([('Started', '2 Dec'), ('Starts again', '2 Jan, with the next bill'), ('Counted', 'Every hour, per project')])
    who = '<p class="type-caption fl-muted" style="margin:0">Everyone in Lahore Transit can see Usage. Only owners see Billing and change the limit.</p>'
    rail = rail_section('Spend limit', limit) + rail_section('This period', period) + rail_section('Who sees this', who)
    return team_board(t, 'Usage', ('Lahore Transit', 'Usage'), with_rail(main, rail, 'Spend limit'))


def billing_main(t):
    head = page_head('Billing', 'Lahore Transit pays through Paddle, which sells Floor for us. Paddle charges your card, adds any tax and sends the receipts.',
                     btn('Receipts in Paddle', 'secondary', lg='paddle', end=I('arrow-up-right', 14)))
    stats = strip([('Plan', 'Paid', '', '$5 a month, then usage', '', None), ('This period so far', '$50.96', '', '$5 base · $45.96 usage', '', t.link('R10-TeamUsage')),
                   ('Spend limit', '$50', '', '92% used · usage only', 'warning', None), ('Next bill', '2 Jan', '', 'About $60 to •••• 4242', '', None)], n=4)
    note = callout('gauge', 'warning', 'You’ve used 92% of your spend limit',
                   'At this pace usage reaches $50 tomorrow. Nothing slows until 7 days after that; raise the limit to keep everything at full speed.',
                   btn('Raise limit', 'secondary', 'sm', href=t.link('R10-TeamSpendLimit')) + btn('See usage', 'ghost', 'sm', href=t.link('R10-TeamUsage')))
    bill = table([('What', '60%', ''), ('Cost', '40%', 'fl-right')],
                 [[cell2('Paid base', '2 Dec to 1 Jan'), '$5.00'],
                  [cell2('Usage past the allowance', f'<a class="r10-link" href="{t.link("R10-TeamUsage")}">13 lines, on Usage</a>'), '$45.96'],
                  [cell2('Tax', 'Paddle adds it on the bill, if your country charges it'), muted('—')]])
    bill_card = card('This period’s bill', bill, desc='So far. Paddle charges it on 2 Jan.', flush=True,
                     foot='<span class="type-caption fl-muted">Total so far</span><span class="r10-grow"></span><b>$50.96</b>')
    pay = (f'<div class="r10-paycard">{logo_tile("visa", 18)}<div class="r10-vhist__body"><span>Visa ending 4242</span>'
           f'<span class="r10-vhist__when">Expires 08/28 · Ahmed Hassan</span></div><span class="r10-grow"></span>'
           f'{btn("Change card", "secondary", "sm", end=I("arrow-up-right", 13))}</div>'
           '<p class="type-caption fl-muted" style="margin:10px 0 0">Floor never sees your card number. Changing it opens Paddle’s own form.</p>')
    details = props([('Company', 'Lahore Transit (Pvt) Ltd'), ('Address', 'Plot 14, Gulberg III, Lahore, Pakistan'),
                     ('Tax number', mono('NTN 4211•••-7')), ('Receipts go to', 'accounts@lahoretransit.pk')])
    def inv(date, what, amt):
        return [muted(date), what, amt, badge('Paid', 'success'), btn('PDF', 'ghost', 'sm', ic='download')]
    invoices = table([('Date', '16%', ''), ('For', '38%', ''), ('Amount', '16%', 'fl-right'), ('', '14%', ''), ('', '16%', 'fl-right')],
                     [inv('2 Dec', 'November: base and usage', '$40.40'), inv('2 Nov', 'First base, when you went Paid', '$5.00')])
    main = (f'{head}{stats}{note}{bill_card}{card("Card", pay)}{card("On the receipts", details, end=btn("Change", "secondary", "sm", ic="pencil"))}'
            f'{card("Receipts", invoices, desc="From Paddle, the seller, with tax shown where it applies.", flush=True)}')
    limit = (meters([('Used', '$45.96 of $50', 92, 'warning')]) +
             '<p class="type-caption fl-muted" style="margin:6px 0 10px">Owners get an email at 50%, 80% and 100%.</p>' +
             btn('Change limit', 'secondary', 'sm', ic='pencil', href=t.link('R10-TeamSpendLimit')))
    owners = props_stack([('Owners', 'Ahmed Hassan, Sana Nadeem'), ('Billing emails', 'Owners and accounts@lahoretransit.pk')])
    leave = ('<p class="type-caption fl-muted" style="margin:0 0 10px">Move to Free when this period ends. Projects past Free’s caps stop growing; nothing is deleted.</p>'
             + btn('Move to Free', 'danger-outline', 'sm'))
    rail = rail_section('Spend limit', limit) + rail_section('Who handles billing', owners) + rail_section('Leave Paid', leave)
    return with_rail(main, rail, 'Spend limit')


def board_team_billing(t):
    return team_board(t, 'Billing', ('Lahore Transit', 'Billing'), billing_main(t))


def board_team_spend_limit(t):
    presets = segmented('Limit', ['$50', '$100', '$250', '$500'], '$100')
    dlg = (f'<div class="fl-dialog" role="dialog" aria-labelledby="sl-t" aria-describedby="sl-d" style="max-width:560px"><div class="fl-dialog__body">'
           f'<div class="fl-dialog__head"><h2 class="fl-dialog__title" id="sl-t">Spend limit</h2>'
           f'<p class="fl-dialog__desc" id="sl-d">The most Lahore Transit’s usage can cost in a month. The $5 base doesn’t count.</p></div>'
           f'<div class="fl-field"><label class="fl-label" for="sl-v">Limit, in US dollars</label>'
           f'<div class="fl-inputwrap fl-inputwrap--affix"><input class="fl-input" id="sl-v" value="100"><span class="fl-affix">a month</span></div>'
           f'<div style="margin-top:8px">{presets}</div>'
           f'<p class="fl-hint">At today’s pace this period costs about $86 in usage, so $100 leaves room.</p></div>'
           f'<div class="r10-told" style="margin:0"><span class="r10-consent__label">If usage reaches it</span>'
           f'<ol class="r10-ol" style="margin-top:8px"><li>For 7 days nothing changes. Owners get an email each day.</li>'
           f'<li>Then new devices can’t join, and each device sends at most one message a minute.</li>'
           f'<li>Apps’ calls get “try again later”, and device events wait up to 24 hours.</li>'
           f'<li>Devices in the field stay connected, and nothing is deleted.</li></ol></div>'
           f'<label class="fl-check"><input class="fl-checkbox" type="checkbox" checked><span class="fl-check__text"><span class="fl-check__label">Email at 50%, 80% and 100%</span>'
           f'<span class="fl-check__hint">To owners and accounts@lahoretransit.pk.</span></span></label>'
           f'<div class="fl-dialog__foot"><button type="button" class="fl-btn fl-btn--ghost">Cancel</button><button type="button" class="fl-btn fl-btn--primary">Save limit</button></div>'
           f'</div><button type="button" class="fl-dialog__close" aria-label="Close">{I("x", 20)}</button></div>')
    overlay = f'<div class="r10-overlay"><div class="fl-backdrop" aria-hidden="true"></div>{dlg}</div>'
    return shell(t, team_sidebar(t, 'Billing', LT_TEAM, LT_ME), panehead('Lahore Transit', 'Billing', pill=False) + billing_main(t),
                 extra=overlay, mobile=mobilebar('Billing', 'Lahore Transit', band=False))


def board_team_go_paid(t):
    head = page_head('Go Paid', '$5 a month for Mehran Farms, with more included. Past that you pay only for what you use, up to a limit you set.',
                     btn('Back to Billing', 'ghost', ic='arrow-left'))
    rows = [('Projects', '2', 'As many as you like'), ('Function calls', '3M', '10M, then $0.30 per 1M'), ('CPU per call', '10 ms', 'Up to 30 s'),
            ('Active devices', '50', '100, then $0.03 each'), ('Device messages', '1M', '10M, then $0.10 per 1M'),
            ('Database', '500 MB', '2 GB, then $0.25 a GB'), ('Files', '1 GB', '10 GB, then $0.025 a GB'), ('Logs kept', '1 day', '7 days'),
            ('Restore to a point in time', 'No', 'Last 7 days')]
    compare = table([('', '34%', ''), ('Free, now', '22%', ''), ('Paid', '44%', '')], [[k, muted(a), b] for k, a, b in rows])
    limit = (f'<div class="r10-radios">{radio_card("$50 a month", "Floor’s default. Usage stops growing there after 7 days’ notice.", on=True, name="gplim")}'
             f'{radio_card("$100 a month", "For a fleet that grows this month.", name="gplim")}'
             f'{radio_card("Another amount", "You can change it any time on Billing.", name="gplim")}</div>')
    paddle = (f'<div class="r10-paddle"><div class="r10-paddle__bar">{logo("paddle", 16)}<b>Paddle</b><span>Secure checkout</span>'
              f'<span class="r10-grow"></span>{I("lock", 13)}</div><div class="r10-paddle__body">'
              f'<div class="r10-paddle__sum"><span>Floor Paid, monthly</span><b>$5.00</b></div>'
              f'<div class="r10-paddle__sum fl-muted" style="font-size:12.5px"><span>Usage past the allowance</span><span>Billed each month after</span></div>'
              f'<div class="fl-field"><label class="fl-label">Email for receipts</label><input class="fl-input" value="saad@mehranfarms.pk"></div>'
              f'<div class="fl-field"><label class="fl-label">Country</label>{select("Country", "Pakistan")}</div>'
              f'<div class="fl-field"><label class="fl-label">Card number</label><input class="fl-input fl-input--mono" value="4242 4242 4242 4242"></div>'
              f'<div class="r10-paddle__row2"><div class="fl-field"><label class="fl-label">Expires</label><input class="fl-input fl-input--mono" value="08 / 28"></div>'
              f'<div class="fl-field"><label class="fl-label">Security code</label><input class="fl-input fl-input--mono" value="•••"></div></div>'
              f'<button type="button" class="fl-btn fl-btn--primary fl-btn--lg" style="width:100%">Pay $5.00 and go Paid</button></div>'
              f'<div class="r10-paddle__foot">Paddle is the seller for this order. It works out tax for your country and emails the receipt.</div></div>')
    main = (f'{head}{card("What changes", compare, desc="Your 2 projects keep everything they have. Caps lift the moment Paddle confirms.", flush=True)}'
            f'{card("Spend limit", limit, desc="The most your usage can cost in a month. The $5 base doesn’t count.")}'
            f'{card("Pay", paddle, desc="Paddle’s checkout, inside this page. Floor never sees the card.")}')
    steps = ''.join(f'<li><i style="--c:var(--faint)"></i><div class="r10-events__text"><b>{a}</b><span>{b}</span></div></li>' for a, b in
                    [('Paddle confirms the card', 'Usually in a few seconds'), ('Caps lift', 'Soil Probes can add its 51st device'),
                     ('The allowance starts', 'From today, for a full month'), ('Next bill on 18 Jan', '$5, plus usage past the allowance')])
    now = (meters([('Active devices', '47 of 50', 94, 'warning'), ('Device messages', '0.8M of 1M', 80, 'warning'), ('Function calls', '1.9M of 3M', 63, '')]) +
           '<p class="type-caption fl-muted" style="margin:6px 0 0">Soil Probes, this month on Free.</p>')
    rail = rail_section('Where you are', now) + rail_section('After you pay', f'<ul class="r10-events">{steps}</ul>')
    return team_board(t, 'Billing', ('Mehran Farms', 'Billing', 'Go Paid'), with_rail(main, rail, 'Where you are'), MF_TEAM, MF_ME)


def board_billing_states(t):
    def pane(team, crumb, body):
        return mini_pane(panehead(team, crumb, pill=False, end=''), body)
    free = pane('Mehran Farms', 'Billing',
                f'<div style="display:flex;align-items:center;gap:10px"><span class="type-title-3" style="color:var(--heading)">Billing</span>{badge("Free", "neutral")}</div>'
                + callout('router', 'warning', 'Soil Probes has 47 of Free’s 50 devices', 'At 50, new devices can’t join. Paid includes 100, then $0.03 each.',
                          btn('Go Paid · $5 a month', 'primary', 'sm', href=t.link('R10-TeamGoPaid')))
                + meters([('Active devices', '47 of 50', 94, 'warning'), ('Device messages', '0.8M of 1M', 80, 'warning')]))
    near = pane('Lahore Transit', 'Projects',
                callout('gauge', 'warning', 'Lahore Transit has used 80% of its spend limit', '$40.10 of $50. Owners see this on every page until they act or the period ends.',
                        btn('Raise limit', 'secondary', 'sm') + btn('Dismiss for today', 'ghost', 'sm'))
                + skel('40%', 'fl-skeleton--title') + skel('70%') + '<span class="fl-skeleton" style="height:90px;border-radius:var(--radius-lg)"></span>')
    reached = pane('Lahore Transit', 'Billing',
                   callout('hourglass', 'warning', 'You reached your $50 spend limit on 19 Dec',
                           'Everything keeps running at full speed until 26 Dec. Raise the limit before then and nothing changes.',
                           btn('Raise limit', 'primary', 'sm') + btn('What slows', 'ghost', 'sm'))
                   + meters([('Used', '$50.00 of $50', 100, 'danger')]))
    slowed = pane('Lahore Transit', 'Billing',
                  callout('octagon-alert', 'danger', 'Usage is slowed since 26 Dec', 'It lifts within a minute of raising the limit.', btn('Raise limit', 'primary', 'sm'))
                  + checks([('router', '', 'New devices can’t join', 'Your 214 devices stay connected.', ''),
                            ('timer', '', 'One message a minute per device', 'Counted, never dropped silently.', ''),
                            ('arrow-up-down', '', 'Apps get “try again later”', '1,204 calls today; events wait 24 hours.', '')]))
    failed = pane('Lahore Transit', 'Billing',
                  callout('credit-card', 'danger', 'Paddle couldn’t charge your card',
                          'Visa ending 4242 was declined on 2 Jan for $60.10. Update it by 16 Jan, or Lahore Transit moves to Free’s caps. Nothing is deleted for 90 days.',
                          btn('Update card in Paddle', 'primary', 'sm', end=I('arrow-up-right', 13)) + btn('Retry', 'ghost', 'sm')))
    mail = ('<div class="r10-mail" aria-label="Email preview"><div class="r10-mail__head"><b>Floor billing</b><span>to ahmed@lahoretransit.pk, sana@lahoretransit.pk</span></div>'
            '<div class="r10-mail__subj">Lahore Transit has used 80% of its spend limit</div>'
            '<p>Hi Ahmed,</p><p>Usage this period is $40.10 of your $50 limit. At this pace it reaches the limit on 19 Dec.</p>'
            '<p>After that, everything runs at full speed for 7 more days, then new devices can’t join and devices slow to one message a minute.</p>'
            f'<div class="r10-actions" style="margin-top:12px">{btn("Raise limit", "primary", "sm")}{btn("See usage", "secondary", "sm")}</div>'
            '<p class="fl-muted" style="font-size:12px">You get this because you own Lahore Transit on Floor.</p></div>')
    email = f'<div class="fl-pane"><div class="r10-frame__body">{mail}</div></div>'
    frames = ''.join([frame('Free', 'near its caps, with the way to Paid', free), frame('80%', 'a note on every page for owners', near),
                      frame('Reached', 'the limit, with 7 days of grace', reached), frame('Slowed', 'after the 7 days', slowed),
                      frame('Card declined', '14 days to fix it', failed), frame('Email', 'what owners get at 80%', email)])
    head = page_head('Billing states', 'What a team sees near and past its limits, and when a payment fails.')
    return team_board(t, 'Billing', ('Lahore Transit', 'Billing', 'States'), stack(head, f'<div class="r10-frames r10-frames--3 r10-frames--tall">{frames}</div>'))


# ================================================================= 10E New project
def tag(kind):
    label = {'toml': 'floor.toml', 'detected': 'Detected', 'default': 'Default', 'edited': 'Edited'}[kind]
    return f'<span class="r10-tag r10-tag--{kind}">{label}</span>'


def field(label, control, src=None, hint=None, wide=False, error=None, fid=None):
    t_ = f'<span style="margin-left:auto">{tag(src)}</span>' if src else ''
    h = f'<p class="fl-hint" style="font-size:13px;line-height:20px">{hint}</p>' if hint else ''
    e = f'<p class="fl-error" style="font-size:13px;line-height:20px">{error}</p>' if error else ''
    return (f'<div class="fl-field{" is-wide" if wide else ""}"><label class="fl-label" style="font-size:13.5px"{f" for={fid}" if fid else ""}>{label}{t_}</label>'
            f'{control}{h}{e}</div>')


def board_newproject(t):
    repo = (f'<section class="fl-card" aria-labelledby="h-repo"><div class="fl-card__header"><h2 class="fl-card__title" id="h-repo">Repository</h2>'
            f'<span class="type-caption fl-muted">From GitHub, through the Floor app</span></div>'
            f'<div class="r10-repo"><span class="r10-repo__mark" aria-hidden="true">{logo("github", 18)}</span><div class="r10-repo__text">'
            f'<span class="r10-repo__name">yarrel/street-lights</span><span class="r10-repo__meta"><span>{I("git-branch", 13)}main</span>'
            f'<span>{I("git-commit-horizontal", 13)}4e1c9a2 · 2 h ago</span><span>{I("lock", 13)}Private</span></span></div>'
            f'{badge("floor.toml found", "success", ic="check")}{btn("Change", "ghost", "sm")}</div></section>')
    callout = (f'<div class="fl-callout">{chip_icon("file-code", "brand")}<div><div class="fl-callout__title">Filled in from floor.toml on main</div>'
               f'<div style="font-size:13.5px">Change anything here. Floor keeps your changes on the project, and can send the ones that belong in floor.toml back as a pull request.</div></div></div>')
    swatches = ('<div class="r10-swatches" role="radiogroup" aria-label="Colour">' + ''.join(
        f'<button type="button" class="r10-swatch" role="radio" aria-checked="{"true" if c == "orange" else "false"}" aria-label="{c.title()}" style="--c:var(--project-{c})"></button>'
        for c in ['orange', 'violet', 'blue', 'green', 'pink', 'red', 'indigo', 'sea']) + '</div>')
    form = ('<div class="r10-form">' +
            field('Name', '<input class="fl-input" id="np-name" value="Street Lights">', 'detected', 'From the repository’s name.', fid='np-name') +
            field('Short name', '<input class="fl-input fl-input--mono" id="np-slug" value="sl">', 'toml',
                  'Its device topics, database and files use it. It can’t change later.', fid='np-slug') +
            field('Production branch', f'<button type="button" class="fl-select"><span class="fl-select__value"><span class="fl-mono">main</span><span class="r10-tag r10-tag--toml">floor.toml</span></span>{I("chevron-down")}</button>',
                  'detected', 'Only a branch with a floor.toml can go live.') +
            field('Colour', swatches, 'default', 'Its dot in the sidebar, switcher and charts.') + '</div>')
    project = (f'<section class="fl-card" aria-labelledby="h-proj"><div class="fl-card__header"><h2 class="fl-card__title" id="h-proj">Project</h2></div>'
               f'<div class="fl-card__body">{form}</div></section>')
    mem = (f'<span class="r10-mini-select" role="button" tabindex="0" aria-label="Memory for api, 256 MB">256 MB{I("chevron-down")}</span>{tag("edited")}')
    rows = [
        ('box', 'api', 'Backend, mounted at <span class="fl-mono">lights.yarrel.com/api</span> · was 128 MB', mem),
        ('globe', 'dashboard', 'Site from <span class="fl-mono">web/dist</span>, served at <span class="fl-mono">lights.yarrel.com</span>', tag('toml')),
        ('link', 'lights.yarrel.com', 'Needs one DNS record. Floor shows it once the project exists.', tag('detected')),
        ('cpu', 'Device sign-in and topics', '<span class="fl-mono">sl:&lt;hardware id&gt;</span> on <span class="fl-mono">sl/…</span>', tag('default')),
        ('database', 'Database, files, key-value and queues', 'Kept apart under <span class="fl-mono">sl</span>', tag('default')),
    ]
    sets = ''.join(f'<div class="r10-setrow"><span class="r10-setrow__icon" aria-hidden="true">{I(ic)}</span><div class="r10-setrow__text"><b>{a}</b><span>{b}</span></div>'
                   f'<div class="r10-setrow__end">{e}</div></div>' for ic, a, b, e in rows)
    sets_card = (f'<section class="fl-card" aria-labelledby="h-sets"><div class="fl-card__header"><div><h2 class="fl-card__title" id="h-sets">What it sets up</h2>'
                 f'<p class="fl-card__desc">Two targets from floor.toml, and a place for its devices and data</p></div><a class="r10-link type-caption" href="#">Open floor.toml</a></div>{sets}</section>')
    foot = (f'<div class="fl-card"><div class="fl-card__body r10-formfoot"><label class="fl-check" style="flex:1 1 320px">'
            f'<input class="fl-checkbox" type="checkbox" checked><span class="fl-check__text"><span class="fl-check__label">Send my change back as a pull request</span>'
            f'<span class="fl-check__hint">One line in floor.toml: api’s memory, 128 to 256 MB. You review it on GitHub.</span></span></label>'
            f'{btn("Cancel", "ghost")}{btn("Create project", "primary")}</div></div>')
    head = (f'<a class="r10-back" href="#">{I("arrow-left", 14)}All projects</a>'
            '<header class="r10-head"><div class="r10-head__text"><h1 class="type-title-1 r10-head__title">New project</h1>'
            '<p class="r10-head__desc">Each product gets one: its own devices, data, messages and deploys, kept apart from the others.</p></div></header>')
    toml = ('<pre class="r10-toml" aria-label="floor.toml">'
            '<span><span class="k">project</span> = <span class="s">"sl"</span></span>'
            '<span> </span>'
            '<span><span class="h">[backend]</span></span>'
            '<span><span class="k">mount</span> = <span class="s">"lights.yarrel.com/api"</span></span>'
            '<span><span class="k">health</span> = <span class="s">"/api/health"</span></span>'
            '<span class="is-changed"><span class="k">memory_mb</span> = 256  <span class="c"># was 128</span></span>'
            '<span> </span>'
            '<span><span class="h">[[sites]]</span></span>'
            '<span><span class="k">name</span> = <span class="s">"dashboard"</span></span>'
            '<span><span class="k">build</span> = <span class="s">"bun run build"</span></span>'
            '<span><span class="k">dir</span> = <span class="s">"web/dist"</span></span>'
            '<span><span class="k">hostname</span> = <span class="s">"lights.yarrel.com"</span></span>'
            '<span><span class="k">spa</span> = true</span>'
            '</pre>')
    after = ('<ol class="r10-ol"><li>Floor builds api and dashboard from main and serves them at lights.yarrel.com.</li>'
             '<li>Devices join with claim codes. Make them in Fleet, or with <span class="fl-mono">floor claim-codes create sl</span>.</li>'
             '<li>Every push to main goes live. Pull requests get previews.</li></ol>')
    rail = (rail_section('floor.toml', toml, '<span class="type-caption fl-faint">1 change</span>', hid='r-toml') +
            rail_section('After you create it', after, hid='r-after'))
    page = (f'<div class="r10-page"><div class="r10-cols"><div class="r10-main" style="gap:var(--space-5)">{head}{repo}{callout}{project}{sets_card}{foot}</div>'
            f'<aside class="r10-rail" aria-label="floor.toml">{rail}</aside></div></div>')
    pane = panehead('Projects', 'New project', pill=False) + page
    mb = mobilebar('New project', 'Yarrel', band=False)
    return shell(t, team_sidebar(t), pane, mobile=mb)


# ================================================================= 10F Settings
def setting(label, desc, control):
    return (f'<div class="fl-setting"><div class="fl-setting__text"><span class="fl-setting__label">{label}</span>'
            f'<span class="fl-setting__desc">{desc}</span></div><div class="fl-setting__control">{control}</div></div>')


def board_settings(t):
    swatches = ('<div class="r10-swatches" role="radiogroup" aria-label="Colour">' + ''.join(
        f'<button type="button" class="r10-swatch" role="radio" aria-checked="{"true" if c == "orange" else "false"}" aria-label="{c.title()}" style="--c:var(--project-{c})"></button>'
        for c in ['orange', 'violet', 'blue', 'green', 'pink', 'red', 'indigo', 'sea']) + '</div>')
    project = (f'<section class="fl-card" aria-labelledby="h-p"><div class="fl-card__header"><h2 class="fl-card__title" id="h-p">The project</h2></div>'
               + setting('Name', 'Shown in the sidebar, on invites and in emails.', '<input class="fl-input" aria-label="Name" value="Street Lights">')
               + setting('Short name', 'Device topics, the database and files use it.', '<span class="fl-mono fl-subtle">sl</span><span class="fl-badge fl-badge--neutral">Can’t change</span>')
               + setting('Colour', 'Its dot in the sidebar, switcher and charts.', swatches)
               + setting('Time zone', 'For schedules, charts and the audit log.', f'<button type="button" class="fl-select" style="width:100%"><span class="fl-select__value">Asia/Karachi (UTC+5)</span>{I("chevron-down")}</button>')
               + f'<div class="fl-card__footer"><span>Changes apply to every environment.</span>{btn("Save", "primary", "sm")}</div></section>')
    hosts = [('lights.yarrel.com', 'dashboard, and api at /api', badge('Ready', 'success', dot='online'), ''),
             ('staging.lights.yarrel.com', 'The same targets on staging', badge('Ready', 'success', dot='online'), ''),
             ('map.lights.yarrel.com', 'Add this record where yarrel.com’s DNS lives. Floor checks every minute.', badge('Waiting for DNS', 'warning'),
              '<div class="fl-code r10-cmd" style="margin-top:10px;padding-right:14px">CNAME  map.lights  →  app.usefloor.dev</div>')]
    hrows = ''.join(
        f'<div class="r10-setrow" style="align-items:flex-start;padding-top:var(--space-3);padding-bottom:var(--space-3)"><span class="r10-setrow__icon" aria-hidden="true">{I("globe")}</span>'
        f'<div class="r10-setrow__text"><b class="fl-mono" style="font-size:13px">{h}</b><span>{d}</span>{x}</div><div class="r10-setrow__end">{b}'
        f'<button type="button" class="r10-iconbtn" aria-label="More for {h}">{I("ellipsis", 14)}</button></div></div>' for h, d, b, x in hosts)
    addresses = (f'<section class="fl-card" aria-labelledby="h-a"><div class="fl-card__header"><div><h2 class="fl-card__title" id="h-a">Addresses</h2>'
                 f'<p class="fl-card__desc">Where its site and apps answer. Floor renews the certificates.</p></div>{btn("Add address", "secondary", "sm", ic="plus")}</div>{hrows}</section>')
    kv = [('Device topics', '<span class="fl-mono">sl/#</span>'), ('Camera paths', '<span class="fl-mono">sl/*</span>'),
          ('Files', '<span class="fl-mono">sl/</span>'), ('Key-value', '<span class="fl-mono">sl</span>'),
          ('Database', f'<a class="r10-link--brand fl-mono" href="{t.link("R10-Sql")}">sl</a>'), ('Cache', '<a class="r10-link--brand fl-mono" href="#">sl</a>'),
          ('Project ID', '<span class="fl-mono" style="font-size:12.5px">0193f2c4-8b1e-7c55</span>'), ('Made', '12 Oct 2026')]
    tenancy = (f'<section class="fl-card" aria-labelledby="h-t"><div class="fl-card__header"><div><h2 class="fl-card__title" id="h-t">What Floor set aside for it</h2>'
               f'<p class="fl-card__desc">Its short name is the prefix everywhere.</p></div></div>'
               f'<div class="fl-card__body"><dl class="r10-dlgrid">{"".join(f"<div><dt>{k}</dt><dd>{v}</dd></div>" for k, v in kv)}</dl></div></section>')
    repo = (f'<section class="fl-card" aria-labelledby="h-r"><div class="fl-card__header"><div><h2 class="fl-card__title" id="h-r">Repository</h2>'
            f'<p class="fl-card__desc">Pushes to its production branch deploy here.</p></div>{btn("Change", "secondary", "sm")}</div>'
            f'<div class="r10-repo"><span class="r10-repo__mark" aria-hidden="true">{logo("github", 18)}</span><div class="r10-repo__text">'
            f'<span class="r10-repo__name">yarrel/street-lights</span><span class="r10-repo__meta"><span>{I("git-branch", 13)}main goes to production</span>'
            f'<span>{I("git-commit-horizontal", 13)}Last push 2 h ago</span></span></div>{badge("Floor app installed", "success", ic="check")}</div></section>')
    danger = (f'<section class="fl-card r10-danger" aria-labelledby="h-d">'
              + f'<div class="fl-setting"><div class="fl-setting__text"><span class="fl-setting__label" id="h-d">Delete this project</span>'
                f'<span class="fl-setting__desc">The project, its addresses and every secret are deleted, and its 312 devices can no longer sign in. You type its short name to confirm.</span></div>'
                f'<div class="fl-setting__control">{btn("Delete project", "danger-outline")}</div></div></section>')
    head = ('<header class="r10-head"><div class="r10-head__text"><h1 class="type-title-1 r10-head__title">General</h1>'
            '<p class="r10-head__desc">Street Lights’ name, addresses and what Floor keeps for it.</p></div></header>')
    changes = [('A', 'Ali', 'changed the time zone to Asia/Karachi', '2 days ago'), ('SK', 'Sara Khan', 'added map.lights.yarrel.com', '5 Dec'),
               ('A', 'Ali', 'renamed the project to Street Lights', '12 Oct'), ('A', 'Ali', 'created the project', '12 Oct')]
    ch = '<ul class="r10-changes">' + ''.join(
        f'<li><span class="fl-avatar fl-avatar--sm">{a}</span><div class="r10-changes__text"><span style="font-size:13px;color:var(--subtle)"><b>{who}</b> {what}</span><span>{when}</span></div></li>'
        for a, who, what, when in changes) + '</ul>'
    envs = props([('Production', '<span class="fl-dot fl-dot--sm fl-dot--online" aria-hidden="true"></span>This one'),
                  ('Staging', '<a class="r10-link fl-mono" href="#">sl-staging</a>')])
    rail = (rail_section('Recent changes', ch, '<a class="r10-link type-caption" href="#">Audit log</a>', hid='r-ch') +
            rail_section('Environments', envs, '<a class="r10-link type-caption" href="#">Manage</a>', hid='r-env'))
    page = (f'<div class="r10-page"><div class="r10-cols"><div class="r10-main" style="gap:var(--space-5)">{head}{project}{addresses}{repo}{tenancy}{danger}</div>'
            f'<aside class="r10-rail" aria-label="History">{rail}</aside></div></div>')
    mb = mobilebar('Street Lights', 'Settings')
    return shell(t, sidebar(t, 'settings', 'General'), panehead('Settings', 'General') + page, mobile=mb)


# ================================================================= 10G Command menu over Home
def board_command(t):
    def item(ic, label, hint, k=None, active=False, href='#'):
        return (f'<a class="fl-command__item{" is-active" if active else ""}" href="{href}" role="option" aria-selected="{"true" if active else "false"}">'
                f'<span class="fl-command__main">{I(ic)}<span><span class="fl-command__label">{label}</span><span class="fl-command__hint"> · {hint}</span></span></span>'
                f'{keys(*k) if k else ""}</a>')
    m = '<mark class="r10-mark">GW-01</mark>'
    lst = ('<div class="fl-command__group">Devices</div>'
           + item('router', f'SL-{m}41', 'Gulberg III · online', active=True, href=t.link('R10-Device'))
           + item('router', f'SL-{m}17', 'Clifton · offline 3 h')
           + item('router', f'SL-{m}02', 'Mall Road · online')
           + '<div class="fl-command__group">Actions</div>'
           + item('terminal', 'Connect to SL-GW-0141', 'opens a terminal', href=t.link('R10-Connect'))
           + item('send', 'Send a command to SL-GW-0141', 'reboot, dim, report now')
           + '<div class="fl-command__group">Go to · Street Lights</div>'
           + item('cpu', 'Fleet › Provisioning', 'claim codes for gateways', ('G', 'P')))
    cmd = (f'<div class="fl-command" role="dialog" aria-label="Search Floor"><div class="fl-command__input">{I("search", 18)}'
           f'<input aria-label="Search Floor" value="gw-01" placeholder="Search projects, devices, people, pages…"><kbd class="fl-kbd">Esc</kbd></div>'
           f'<div class="fl-command__list" role="listbox" aria-label="Results">{lst}</div>'
           f'<div class="fl-command__foot"><span>{keys("↵")}Open</span><span>{keys("↑", "↓")}Move</span>'
           f'<span style="margin-left:auto">{I("sparkle", 13, style="color:var(--brand)")}Ask Floor about “gw-01”{keys("Tab")}</span></div></div>')
    overlay = f'<div class="r10-overlay"><div class="fl-backdrop" aria-hidden="true"></div>{cmd}</div>'
    return board_home(t, overlay)


# ================================================================= 10I / 10J SQL editor
SQL_KW = {'select', 'from', 'where', 'join', 'left', 'on', 'as', 'group', 'by', 'order', 'limit', 'with', 'and', 'or', 'not', 'is', 'null',
          'desc', 'asc', 'filter', 'interval', 'update', 'set', 'in', 'begin', 'commit', 'rollback', 'insert', 'into', 'values', 'delete'}
SQL_FN = {'count', 'min', 'max', 'avg', 'round', 'now', 'st_contains', 'st_distance', 'sum'}


def sql_html(line):
    import re
    out, pos = [], 0
    for m in re.finditer(r"(--.*$)|('[^']*')|(\b\d+(?:\.\d+)?\b)|([A-Za-z_][A-Za-z0-9_]*)|(\s+)|(.)", line):
        com, s, num, word, ws, other = m.groups()
        if com:
            out.append(f'<span class="m">{esc(com)}</span>')
        elif s:
            out.append(f'<span class="s">{esc(s)}</span>')
        elif num:
            out.append(f'<span class="d">{num}</span>')
        elif word:
            low = word.lower()
            nxt = line[m.end():m.end() + 1]
            if low in SQL_FN and nxt == '(':
                out.append(f'<span class="f">{word}</span>')
            elif low in SQL_KW:
                out.append(f'<span class="k">{word}</span>')
            else:
                out.append(word)
        else:
            out.append(esc(ws or other))
    return ''.join(out)


def esc(s):
    return s.replace('&', '&amp;').replace('<', '&lt;').replace('>', '&gt;')


def editor(sql, cur=None, err=None, cursor_end=True):
    lines = sql.strip('\n').split('\n')
    rows = []
    for i, ln in enumerate(lines, 1):
        cls = ' is-cur' if i == cur else (' is-err' if i == err else '')
        code = sql_html(ln) or ' '
        if i == cur and cursor_end:
            code += '<span class="t-cursor" aria-hidden="true"></span>'
        rows.append(f'<div class="r10-ln{cls}"><span class="n">{i}</span><span class="c">{code}</span></div>')
    return f'<div class="r10-editor" role="textbox" aria-multiline="true" aria-label="SQL">{"".join(rows)}</div>'


QUERY_READ = '''
-- Lights that went quiet, by zone
with quiet as (
  select id from lights
  where last_seen < now() - interval '15 minutes'
)
select z.name as zone,
       count(l.id) as lights,
       count(q.id) as silent,
       min(l.last_seen) filter (where q.id is not null) as quiet_since,
       round(avg(l.lamp_watts)) as avg_watts
from lights l
join zones z on st_contains(z.area, l.position)
left join quiet q on q.id = l.id
group by z.name
order by silent desc, zone;
'''

QUERY_WRITE = '''
-- Dim Clifton to 70% from 23:00 to 05:00 while its mains are weak
update schedules
set    dim_level = 70
where  zone_id = (select id from zones where name = 'Clifton')
  and  (starts_at >= '23:00' or starts_at < '05:00');
'''

TABLES = [('lights', '296'), ('gateways', '16'), ('zones', '6'), ('schedules', '36'), ('outages', '1,204'), ('work_orders', '87')]
LIGHT_COLS = [('key', 'id', 'uuid'), (None, 'hardware_id', 'text'), (None, 'zone_id', 'int4'), (None, 'position', 'geometry'),
              (None, 'lamp_watts', 'int4'), (None, 'last_seen', 'timestamptz'), (None, 'installed_at', 'date')]


def askbar():
    return (f'<div class="r10-askbar">{I("sparkle", 14)}<span>Ask Floor to write or fix this query: “which zones went dark last night?”</span>{keys("⌘", "I")}</div>')


def results_read():
    widths = ['26%', '14%', '14%', '30%', '16%']
    heads = [('zone', 'text', ''), ('lights', 'int8', ' class="is-num"'), ('silent', 'int8', ' class="is-num"'),
             ('quiet_since', 'timestamptz', ''), ('avg_watts', 'numeric', ' class="is-num"')]
    th = ''.join(f'<th scope="col" style="width:{w}"{c}><span>{h}<small>{ty}</small></span></th>' for (h, ty, c), w in zip(heads, widths))
    data = [('Clifton', 42, 4, '2026-12-17 11:24:07+05', 60), ('Model Town', 37, 2, '2026-12-15 21:40:12+05', 60),
            ('Gulberg III', 48, 1, '2026-12-17 13:02:55+05', 45), ('DHA Phase 5', 55, 0, None, 75),
            ('Johar Town', 53, 0, None, 60), ('Mall Road', 61, 0, None, 60)]
    rows = ''.join(
        f'<tr><td><span>{z}</span></td><td class="is-num"><span>{a}</span></td><td class="is-num"><span>{s}</span></td>'
        f'<td class="is-mono"><span>{q if q else "<span class=r10-null>null</span>"}</span></td><td class="is-num"><span>{w}</span></td></tr>'
        for z, a, s, q, w in data)
    bar = (f'<div class="r10-results__bar"><div class="r10-utabs" role="tablist" aria-label="Output">'
           f'<button type="button" class="r10-utab" role="tab" aria-selected="true">Results <span>6</span></button>'
           f'<button type="button" class="r10-utab" role="tab" aria-selected="false">Explain</button>'
           f'<button type="button" class="r10-utab" role="tab" aria-selected="false">History <span>23</span></button></div>'
           f'<span class="r10-results__meta">{I("lock", 13)}6 rows in 38 ms, read only</span>'
           f'<button type="button" class="r10-iconbtn" aria-label="Copy the rows">{I("copy", 14)}</button>{btn("CSV", "secondary", "sm", ic="download")}</div>')
    table = f'<table class="r10-grid" style="width:100%"><thead><tr>{th}</tr></thead><tbody>{rows}</tbody></table>'
    return f'<section class="r10-results" aria-label="Results">{bar}{table}</section>'


def sqlbar(mode, pos):
    return (f'<div class="r10-sqlbar"><span>{I("database", 12)}<span class="fl-mono">sl</span> as <span class="fl-mono">sl_app</span></span>'
            f'<span>{I("timer", 12)}Stops after 30 s · first 1,000 rows</span><span>{I("history", 12)}{mode}</span><span>{pos}</span></div>')


# ---------------------------------------------------------------- 10K SQL editor with Ask Floor open
QUERY_ASK = '''
-- Which zones went dark last night, 18:00 to 06:00
select z.name as zone,
       count(*) as outages,
       count(distinct o.light_id) as lights,
       min(o.started_at)::time(0) as first,
       max(coalesce(o.ended_at, now()) - o.started_at) as longest
from outages o
join lights l on l.id = o.light_id
join zones z on st_contains(z.area, l.position)
where o.started_at >= date_trunc('day', now()) - interval '6 hours'
  and o.started_at <  date_trunc('day', now()) + interval '6 hours'
group by z.name
order by outages desc;
'''


def floor_wrote():
    return (f'<div class="r10-askbar is-floor">{I("sparkle", 14)}<span>Floor wrote this query from your question, and ran it read only.</span>'
            f'{btn("Undo", "ghost", "sm", ic="undo-2")}</div>')


def results_ask():
    widths = ['30%', '16%', '14%', '18%', '22%']
    heads = [('zone', 'text', ''), ('outages', 'int8', ' class="is-num"'), ('lights', 'int8', ' class="is-num"'),
             ('first', 'time', ''), ('longest', 'interval', '')]
    th = ''.join(f'<th scope="col" style="width:{w}"{c}><span>{h}<small>{ty}</small></span></th>' for (h, ty, c), w in zip(heads, widths))
    data = [('Clifton', 9, 6, '01:12:09', '02:40:00'), ('Model Town', 3, 2, '22:05:41', '00:48:10'), ('Gulberg III', 1, 1, '03:31:20', '00:12:44')]
    rows = ''.join(f'<tr><td><span>{z}</span></td><td class="is-num"><span>{o}</span></td><td class="is-num"><span>{n}</span></td>'
                   f'<td class="is-mono"><span>{a}</span></td><td class="is-mono"><span>{b}</span></td></tr>' for z, o, n, a, b in data)
    bar = (f'<div class="r10-results__bar"><div class="r10-utabs" role="tablist" aria-label="Output">'
           f'<button type="button" class="r10-utab" role="tab" aria-selected="true">Results <span>3</span></button>'
           f'<button type="button" class="r10-utab" role="tab" aria-selected="false">Explain</button>'
           f'<button type="button" class="r10-utab" role="tab" aria-selected="false">History <span>24</span></button></div>'
           f'<span class="r10-results__meta">{I("lock", 13)}3 rows in 41 ms, read only</span>'
           f'<button type="button" class="r10-iconbtn" aria-label="Copy the rows">{I("copy", 14)}</button>'
           f'<button type="button" class="r10-iconbtn" aria-label="Download as CSV">{I("download", 14)}</button></div>')
    table = f'<table class="r10-grid" style="width:100%"><thead><tr>{th}</tr></thead><tbody>{rows}</tbody></table>'
    return f'<section class="r10-results" aria-label="Results">{bar}{table}</section>'


def ask_pane(t):
    head = (f'<header class="r10-askpane__head"><span class="r10-askpane__title">{I("sparkle", 17)}Ask Floor</span>'
            f'<span class="r10-grow"></span>'
            f'<button type="button" class="r10-iconbtn" aria-label="Conversations">{I("history", 15)}</button>'
            f'<button type="button" class="r10-iconbtn" aria-label="New conversation">{I("plus", 15)}</button>'
            f'<a class="r10-iconbtn" href="{t.link("R10-Sql")}" aria-label="Fold Ask Floor">{I("panel-right-close", 15)}</a></header>')
    you = '<div class="r10-bubble">which zones went dark last night?</div>'
    steps = (f'<div class="r10-trace"><button type="button" class="r10-trace__head" aria-expanded="true">{I("check", 13)}'
             f'<span>Read 3 tables, ran 1 query</span>{I("chevron-down", 13)}</button>'
             f'<ul class="r10-trace__list">'
             f'<li>{I("table", 13)}<span>Read the columns of <code>outages</code>, <code>lights</code> and <code>zones</code></span></li>'
             f'<li>{I("file-code", 13)}<span>Wrote the query in the editor</span></li>'
             f'<li>{I("lock", 13)}<span>Ran it read only, 41 ms</span></li></ul></div>')
    answer = ('<div class="r10-answer"><p><b>Clifton</b> went dark the most: 9 outages on 6 lights. The first was at 01:12 and the longest '
              'lasted 2 h 40 min.</p><p>Model Town had 3 and Gulberg III had 1. The other three zones stayed lit all night.</p>'
              '<p class="r10-answer__note">I took last night as 18:00 to 06:00 your time. The query is in the editor if you want to change it.</p></div>')
    chips = ''.join(f'<button type="button" class="r10-chip">{c}</button>' for c in
                    ['Show Clifton’s outages on the map', 'Save this query', 'Which gateway serves those 6 lights?'])
    body = f'<div class="r10-askpane__body">{you}{steps}{answer}<div class="r10-chips">{chips}</div></div>'
    composer = (f'<div class="r10-composer"><div class="r10-composer__box"><span class="r10-composer__ph">Ask a follow-up…</span>'
                f'<button type="button" class="r10-composer__send" aria-label="Send">{I("arrow-up", 15)}</button></div>'
                f'<div class="r10-composer__meta"><span>On SQL editor · sees the query and the results</span><span>Enter sends</span></div></div>')
    return f'<aside class="fl-pane r10-askpane" aria-label="Ask Floor">{head}{body}{composer}</aside>'


# ---------------------------------------------------------------- SQL editor, two columns (Ali, 17 Dec)
# No pane of its own for tables: the page holds query tabs; Tables and Queries are menus in the pane header.
def sql_panehead(t, ask_open=False, tables_open=False):
    exp = ' aria-expanded="true"' if tables_open else ' aria-expanded="false"'
    tables = (f'<button type="button" class="fl-btn fl-btn--ghost fl-btn--sm r10-menubtn"{exp} aria-haspopup="dialog">'
              f'{I("table")}<span>Tables</span>{I("chevron-down", 12)}</button>')
    queries = (f'<button type="button" class="fl-btn fl-btn--ghost fl-btn--sm r10-menubtn" aria-expanded="false" aria-haspopup="menu">'
               f'{I("file-code")}<span>Queries</span>{I("chevron-down", 12)}</button>')
    ask = '' if ask_open else (f'<span class="r10-vsep" aria-hidden="true"></span>'
                               f'<a class="fl-ask" href="{t.link("R10-SqlAsk")}">{I("sparkle", 14)}Ask Floor</a>')
    return panehead('Data', 'SQL editor', end=tables + queries + ask)


def qbar(t, tabs, read_only=True, compact=False):
    """Open queries as tabs on the left; where it runs and how on the right."""
    out = []
    for name, state, active in tabs:
        dot = '<span class="r10-qtab__dot" aria-label="Not saved"></span>' if state == 'unsaved' else ''
        close = f'<span class="r10-qtab__x" aria-label="Close">{I("x", 12)}</span>' if active else ''
        out.append(f'<a class="r10-qtab" role="tab" href="{t.link("R10-Sql")}" aria-selected="{"true" if active else "false"}">'
                   f'{dot}<span class="r10-qtab__name">{name}</span>{close}</a>')
    tabs_html = (f'<div class="r10-qtabs" role="tablist" aria-label="Open queries">{"".join(out)}'
                 f'<button type="button" class="r10-iconbtn" aria-label="New query">{I("plus", 14)}</button></div>')
    sw = (f'<label class="fl-check"><input class="fl-switch" type="checkbox"{" checked" if read_only else ""}>'
          f'<span class="fl-check__label">Read only</span></label>')
    run = btn('Run', 'primary', 'sm', ic='play', end=keys('⌘', '↵'), extra=' ')
    run = run.replace('class="fl-btn fl-btn--primary fl-btn--sm"', 'class="fl-btn fl-btn--primary fl-btn--sm r10-runbtn"')
    save = btn('', 'secondary', 'sm', ic='save', aria='Save') if compact else btn('Save', 'secondary', 'sm', ic='save')
    explain = '' if compact else btn('Explain', 'ghost', 'sm')
    return (f'<div class="r10-qbar">{tabs_html}<span class="r10-grow"></span>{badge("Production", "neutral", dot="online")}{sw}'
            f'<span class="r10-vsep" aria-hidden="true"></span>{explain}{save}{run}</div>')


ZONE_COLS = [('key', 'id', 'int4'), (None, 'name', 'text'), (None, 'area', 'geometry')]


def tables_menu(expand='lights', cols=LIGHT_COLS, cls=''):
    search = (f'<div class="r10-tmenu__search"><label class="r10-search">{I("search", 14)}<span class="fl-sr">Find a table or column</span>'
              f'<input class="fl-input" type="search" placeholder="Find a table or column"></label></div>')
    col_html = ''.join(f'<div class="r10-tree__col">{I("key", 12) if k else "<i></i>"}<span>{c}</span><span>{ty}</span></div>' for k, c, ty in cols)
    rows = ''
    for name, n in TABLES:
        open_ = name == expand
        rows += (f'<a class="r10-tree__row" href="#" aria-expanded="{"true" if open_ else "false"}">{I("chevron-down" if open_ else "chevron-right", 12)}'
                 f'{I("table")}<span class="r10-tree__name fl-mono">{name}</span><span class="r10-tree__meta">{n} rows</span></a>')
        if open_:
            rows += f'<div class="r10-tree__cols">{col_html}</div>'
    tree = (f'<div class="r10-tree">{rows}<p class="r10-tree__note">Made by migrations in yarrel/street-lights. '
            f'Click a name to put it in the query.</p></div>')
    foot = f'<div class="r10-schema__foot">{logo("postgresql", 13)}<span class="fl-mono">sl</span> · Postgres 16 with PostGIS · 8.6 GB</div>'
    return f'<div class="r10-tmenu{cls}" role="dialog" aria-label="Tables">{search}{tree}{foot}</div>'


def queries_menu():
    search = (f'<div class="r10-tmenu__search"><label class="r10-search">{I("search", 14)}<span class="fl-sr">Find a query</span>'
              f'<input class="fl-input" type="search" placeholder="Find a query"></label></div>')
    def row(name, meta, current=False):
        cur = ' aria-current="page"' if current else ''
        return (f'<a class="r10-tree__row" href="#"{cur}>{I("file-code")}<span class="r10-tree__name">{name}</span>'
                f'<span class="r10-tree__meta">{meta}</span></a>')
    tree = (f'<div class="r10-tree"><div class="r10-tree__group">Shared with Street Lights</div>'
            f'{row("Lights that went quiet", "You · 2 d", True)}{row("Daily outage report", "Sara · 5 d")}'
            f'<div class="r10-tree__group">Only you</div>{row("Battery under 20%", "1 h")}{row("Gateways per zone", "3 d")}'
            f'<div class="r10-tree__group">Recent runs</div>{row("Untitled query", "14:02")}{row("Which zones went dark last night", "08:41")}</div>')
    foot = f'<div class="r10-schema__foot">{I("history", 13)}Every run is in History, saved or not</div>'
    return f'<div class="r10-tmenu is-static" role="menu" aria-label="Queries">{search}{tree}{foot}</div>'


def board_sql(t):
    tabs = [('Lights that went quiet', 'saved', True), ('Daily outage report', 'saved', False)]
    body = (f'<div class="r10-sql">{qbar(t, tabs)}{askbar()}'
            f'{editor(QUERY_READ, cur=15)}{results_read()}{sqlbar("Every run is kept in the audit log", "Ln 15, Col 27")}</div>')
    mb = mobilebar('SQL editor', 'Street Lights')
    side = sidebar(t, 'data', 'SQL editor').replace(
        f'<button type="button" class="fl-nav__row">{I("sparkle", 15)}<span>Ask Floor</span>{keys("⌘", "J")}</button>',
        f'<a class="fl-nav__row" href="{t.link("R10-SqlAsk")}">{I("sparkle", 15)}<span>Ask Floor</span>{keys("⌘", "J")}</a>')
    return shell(t, side, sql_panehead(t) + body, mobile=mb)


def board_sql_write(t):
    th = ''.join(f'<th scope="col" style="width:{w}"{c}><span>{h}<small>{ty}</small></span></th>' for h, ty, w, c in
                 [('id', 'int4', '12%', ' class="is-num"'), ('zone', 'text', '22%', ''), ('starts_at', 'time', '22%', ''), ('dim_level', 'int4', '44%', '')])
    diff = [(31, '23:00', 100), (32, '00:00', 85), (33, '03:00', 85)]
    rows = ''.join(f'<tr><td class="is-num"><span>{i}</span></td><td><span>Clifton</span></td><td class="is-mono"><span>{s_}</span></td>'
                   f'<td class="is-mono"><span><del>{a_}</del>  →  <ins>70</ins></span></td></tr>' for i, s_, a_ in diff)
    review = (f'<section class="r10-results r10-diff" aria-label="Review before commit"><div class="r10-results__bar"><div class="r10-utabs" role="tablist" aria-label="Output">'
              f'<button type="button" class="r10-utab" role="tab" aria-selected="true">Review <span>3 rows</span></button>'
              f'<button type="button" class="r10-utab" role="tab" aria-selected="false">Explain</button>'
              f'<button type="button" class="r10-utab" role="tab" aria-selected="false">History <span>24</span></button></div>'
              f'<span class="r10-results__meta">{spinner_badge("Waiting for you")}</span></div>'
              f'<div class="r10-review__lead"><b>3 rows change in <span class="fl-mono">schedules</span>, all in Clifton.</b> '
              f'Floor ran it inside a transaction and stopped before the commit, so nothing has changed yet.</div>'
              f'<table class="r10-grid" style="width:100%"><thead><tr>{th}</tr></thead><tbody>{rows}</tbody></table>'
              f'<div class="r10-review__foot"><span>{I("history", 13)}The SQL, who ran it and these 3 rows go to the audit log. '
              f'Rolls back by itself in 52 s.</span>{btn("Roll back", "secondary", "sm", ic="undo-2")}{btn("Commit 3 rows", "primary", "sm")}</div></section>')
    tabs = [('Lights that went quiet', 'saved', False), ('Untitled query', 'unsaved', True)]
    body = (f'<div class="r10-sql">{qbar(t, tabs, read_only=False)}{askbar()}'
            f'{editor(QUERY_WRITE, cur=5)}{review}'
            f'{sqlbar("Writes ask before they commit", "Ln 5, Col 53")}</div>')
    mb = mobilebar('SQL editor', 'Street Lights')
    return shell(t, sidebar(t, 'data', 'SQL editor'), sql_panehead(t) + body, mobile=mb)


def board_sql_ask(t):
    tabs = [('Which zones went dark last night', 'unsaved', True)]
    code = editor(QUERY_ASK, cur=13).replace('class="r10-ln', 'class="r10-ln is-added')  # lines Floor wrote
    body = (f'<div class="r10-sql">{qbar(t, tabs, compact=True)}{floor_wrote()}{code}{results_ask()}'
            f'{sqlbar("Every run is kept in the audit log", "Ln 13, Col 22")}</div>')
    side = sidebar(t, 'data', 'SQL editor').replace(
        f'<button type="button" class="fl-nav__row">{I("sparkle", 15)}<span>Ask Floor</span>',
        f'<button type="button" class="fl-nav__row" aria-pressed="true">{I("sparkle", 15)}<span>Ask Floor</span>')
    mb = mobilebar('SQL editor', 'Street Lights')
    return shell(t, side, sql_panehead(t, ask_open=True) + body, mobile=mb, extra=ask_pane(t))


# ================================================================= 10H States
def skel(w, cls='fl-skeleton--text', style=''):
    return f'<span class="fl-skeleton {cls}" style="width:{w};{style}"></span>'


def mini_pane(head, body):
    return f'<div class="fl-pane">{head}<div class="r10-frame__body">{body}</div></div>'


def frame(kind, what, pane):
    return f'<figure class="r10-frame" style="margin:0"><figcaption class="r10-frame__label"><b>{kind}</b>· {what}</figcaption>{pane}</figure>'


def board_states(t):
    h_home = panehead('Home', end='')
    loading_home = mini_pane(h_home,
        skel('46%', 'fl-skeleton--title') + skel('72%') +
        '<div class="r10-strip" style="--n:3">' + ''.join(
            f'<div class="r10-strip__cell" style="gap:10px">{skel("60%")}{skel("40%", "fl-skeleton--title")}{skel("70%")}</div>' for _ in range(3)) + '</div>'
        '<div class="fl-card"><div class="fl-card__body" style="display:flex;flex-direction:column;gap:12px">' + skel('30%') +
        '<span class="fl-skeleton" style="height:120px;border-radius:var(--radius-lg)"></span></div></div>')
    rows = ''.join(f'<div class="r10-row" style="gap:12px"><span class="fl-skeleton fl-skeleton--circle" style="width:10px;height:10px"></span>'
                   f'{skel("88px")}{skel(w, style="flex:0 1 auto")}<span style="margin-left:auto">{skel("28px")}</span></div>' for w in ['40%', '32%', '46%', '36%', '30%', '42%', '38%'])
    loading_list = (f'<div class="fl-pane"><div class="r10-listhead">{project_pill()}<span class="r10-slash" aria-hidden="true">/</span>'
                    f'<span class="r10-listhead__title">Devices</span>{skel("24px", style="margin-left:4px")}</div>'
                    f'<div class="r10-filters">{"".join(skel(w, "", "height:28px;border-radius:999px") for w in ["58px", "74px", "70px", "66px"])}</div>{rows}</div>')
    empty_dev = mini_pane(panehead('Fleet', 'Devices', end=''),
        f'<div class="fl-empty" style="padding:var(--space-6) var(--space-4)"><span class="fl-chip-icon fl-chip-icon--lg">{I("router")}</span>'
        f'<span class="fl-empty__title">No devices yet</span><span class="fl-empty__text">Devices join with a claim code from their label. Make codes for a batch, or try a simulated device first.</span>'
        f'<div class="fl-empty__actions">{btn("Make claim codes", "primary", ic="plus")}{btn("Simulate a device", "secondary", ic="cpu")}</div></div>'
        '<pre class="fl-code r10-cmd" style="padding-right:14px"><span class="fl-c-dim"># or from your terminal</span>\nfloor claim-codes create sl --count 20</pre>')
    empty_dep = mini_pane(panehead('Code', 'Deploys', end=''),
        f'<div class="fl-empty" style="padding:var(--space-6) var(--space-4)"><span class="fl-chip-icon fl-chip-icon--lg">{I("rocket")}</span>'
        f'<span class="fl-empty__title">Nothing deployed yet</span><span class="fl-empty__text">Push to <span class="fl-mono">main</span> on yarrel/street-lights and Floor builds what its floor.toml lists.</span>'
        f'<div class="fl-empty__actions">{btn("Open floor.toml", "secondary", ic="file-code")}{btn("Deploy main", "primary", ic="rocket")}</div></div>'
        '<ol class="r10-ol" style="padding:0 var(--space-2)"><li>Add a <span class="fl-mono">[backend]</span> or <span class="fl-mono">[[sites]]</span> to floor.toml.</li><li>Push to main. Floor builds it and keeps the old version up until the new one passes.</li></ol>')
    error = mini_pane(panehead('Fleet', 'Devices', end=''),
        f'<div class="fl-empty" style="padding:var(--space-6) var(--space-4)"><span class="fl-chip-icon fl-chip-icon--lg fl-chip-icon--danger">{I("circle-alert")}</span>'
        f'<span class="fl-empty__title">Couldn’t load devices</span><span class="fl-empty__text">Floor didn’t answer in 10 seconds. Your devices are fine; this page just couldn’t ask about them.</span>'
        f'<div class="fl-empty__actions">{btn("Try again", "primary", ic="refresh-cw")}{btn("Copy details", "secondary", ic="copy")}</div></div>'
        '<div class="fl-callout" style="font-size:13px">' + chip_icon('info') + '<div>Request <span class="fl-mono">req_7KQ2M</span> · 14:32:08. Send it to Floor support if this keeps happening.</div></div>')
    offline = mini_pane(panehead('Fleet', 'Devices', 'SL-GW-0117', end=''),
        f'<div style="display:flex;flex-wrap:wrap;align-items:center;gap:10px"><span class="type-title-3" style="color:var(--heading)">SL-GW-0117</span>{badge("Offline 3 h", "danger")}</div>'
        f'<div style="display:flex;flex-wrap:wrap;gap:8px">{btn("Send command", "secondary", ic="send", extra=" disabled")}{btn("Connect", "primary", ic="terminal", extra=" disabled")}</div>'
        f'<div class="fl-callout" style="font-size:13.5px">{chip_icon("wifi-off")}<div><div class="fl-callout__title">Connect works once it’s back</div>'
        f'Last message 11:24 from Clifton, Karachi. Its lights keep their schedule while it’s away.</div></div>'
        f'<label class="fl-check"><input class="fl-switch" type="checkbox" checked><span class="fl-check__text"><span class="fl-check__label" style="font-size:13.5px">Tell me when it’s back</span>'
        f'<span class="fl-check__hint">One email, the moment it reconnects</span></span></label>')
    sh = panehead('Data', 'SQL editor', end='')
    err_sql = 'select hardware_id, last_seen_at\nfrom lights\nwhere zone_id = 4;'
    sql_err = mini_pane(sh,
        f'<div class="r10-mini-editor">{editor(err_sql, err=1, cursor_end=False)}</div>'
        f'<div class="fl-callout" style="font-size:13.5px">{chip_icon("circle-alert", "danger")}<div><div class="fl-callout__title">'
        f'Column <span class="fl-mono">last_seen_at</span> doesn’t exist</div>Line 1. <span class="fl-mono">lights</span> has '
        f'<span class="fl-mono">last_seen</span>. Postgres error 42703.'
        f'<div style="display:flex;gap:8px;margin-top:12px">{btn("Use last_seen", "secondary", "sm", ic="sparkle")}{btn("Copy error", "ghost", "sm")}</div></div></div>')
    sql_slow = mini_pane(sh,
        f'<div class="fl-empty" style="padding:var(--space-5) var(--space-3)"><span class="fl-chip-icon fl-chip-icon--lg">{I("timer")}</span>'
        f'<span class="fl-empty__title">Stopped after 30 seconds</span><span class="fl-empty__text">It was read only, so nothing changed. '
        f'Explain shows where the time went; a time range on outages usually fixes it.</span>'
        f'<div class="fl-empty__actions">{btn("Explain it", "primary")}{btn("Run for 2 minutes", "secondary")}</div></div>')
    no_db = mini_pane(panehead('Data', 'SQL editor', end=''),
        f'<div class="fl-empty" style="padding:var(--space-6) var(--space-3)"><span class="fl-chip-icon fl-chip-icon--lg">{I("database")}</span>'
        f'<span class="fl-empty__title">Street Lights has no database yet</span><span class="fl-empty__text">Create one and your backend gets it as '
        f'<span class="fl-mono">DATABASE_URL</span> on its next deploy. Postgres 16, with PostGIS if you want it.</span>'
        f'<div class="fl-empty__actions">{btn("Create database", "primary", ic="plus")}</div></div>')
    ro_sql = 'update schedules\nset    dim_level = 70\nwhere  zone_id = 4;'
    sql_ro = mini_pane(sh,
        f'<div class="r10-mini-editor">{editor(ro_sql, cursor_end=False)}</div>'
        f'<div class="fl-callout" style="font-size:13.5px">{chip_icon("lock")}<div><div class="fl-callout__title">'
        f'Read only is on, so this didn’t run</div>It changes rows in <span class="fl-mono">schedules</span>. Turn Read only off to run it; '
        f'you’ll see the rows it changes before anything commits.'
        f'<div style="display:flex;gap:8px;margin-top:12px">{btn("Turn off and run", "secondary", "sm")}</div></div></div>')
    frames = (frame('Loading', 'Home: the page keeps its shape while numbers arrive', loading_home)
              + frame('Loading', 'Device list: rows, not a spinner', loading_list)
              + frame('Empty', 'Devices: two ways to add the first one', empty_dev)
              + frame('Empty', 'Deploys: what to push', empty_dep)
              + frame('Error', 'Say what failed and what still works', error)
              + frame('Offline device', 'Disabled with the reason beside it', offline)
              + frame('SQL error', 'The line is marked, and Floor offers the fix', sql_err)
              + frame('SQL too slow', 'Stopped at 30 s, and says nothing changed', sql_slow)
              + frame('No database yet', 'One button, and what the backend gets', no_db)
              + frame('SQL tables', 'Tables in the pane header: every table and column', tables_menu('zones', ZONE_COLS, ' is-static'))
              + frame('SQL queries', 'Queries in the pane header: shared, yours, recent', queries_menu())
              + frame('SQL read only', 'A write with Read only on says why it stopped', sql_ro))
    head = ('<header class="r10-sheet__head"><span class="type-overline fl-faint">Round 10 · States</span>'
            '<h1 class="type-title-1" style="color:var(--heading)">Loading, empty, error and offline</h1>'
            '<p class="type-body fl-muted">Every page keeps its layout while it loads, says what to do when it’s empty, and names what failed. Built from the same components as the screens.</p></header>')
    return f'<div class="fl r10-sheet" data-theme="{t.name}">{head}<div class="r10-frames">{frames}</div></div>'


# ================================================================= Phone
def phone_home(t):
    needs_card, stats, chart, fleet, activity = home_main(t, phone=True)
    intro = ('<header class="r10-head"><div class="r10-head__text"><h1 class="type-title-2 r10-head__title">Street Lights</h1>'
             '<p class="r10-head__desc">312 devices and 4 cameras. 4 things need you.</p></div></header>')
    body = f'<div class="r10-phone__body">{intro}{needs_card}{stats}{fleet}{activity}</div>'
    return f'<div class="fl r10-phone" data-theme="{t.name}">{mobilebar("Street Lights", "Home")}{body}</div>'


def phone_devices(t):
    srch = (f'<div style="padding:var(--space-3) var(--space-4) 0"><label class="r10-search" style="flex:none;width:100%">{I("search", 14)}<span class="fl-sr">Search devices</span>'
            f'<input class="fl-input" type="search" placeholder="ID or site" style="min-height:38px;font-size:14px"></label></div>')
    body = (f'<div class="r10-phone__body r10-phone__body--flush">{srch}<div style="padding-top:var(--space-1)">{filters()}</div>'
            f'<div class="r10-scroll">{list_rows(limit_online=6)}</div></div>')
    mb = mobilebar('Devices', 'Street Lights · 312', right='plus', right_label='Add devices')
    return f'<div class="fl r10-phone" data-theme="{t.name}">{mb}{body}</div>'


def phone_connect(t):
    mb = mobilebar('SL-GW-0141', 'Terminal · 00:12:31', left='arrow-left', right='circle-stop', right_label='End session', band=False)
    rec = ('<div style="display:flex;align-items:center;gap:10px;padding:10px 16px;background:#0a0b0c;border-bottom:1px solid rgba(255,255,255,.06);font-size:12px;color:#7a7f87">'
           '<span class="r10-live-dot" aria-hidden="true"></span><span style="color:#e3e4e6">pi@sl-gw-0141</span><span class="fl-rec" style="margin-left:auto">Recording</span></div>')
    screen = TERM.replace('since Mon 2026-12-14 08:20:41 PKT; 6h ago', 'since 08:20; 6h ago').replace('Dec 14 ', '').replace(' sl-gw-0141 floor-agent[812]:', '')
    term = (f'<section class="fl-terminal" aria-label="Terminal on SL-GW-0141" style="flex:1 1 auto;border-radius:0;border:0">'
            f'<div class="fl-terminal__screen" role="log" style="font-size:11.5px;line-height:17px;padding:12px 14px">{screen}</div></section>')
    kb = ('<div class="r10-keys" aria-label="Extra keys">' + ''.join(f'<span class="r10-key">{k}</span>' for k in ['Esc', 'Tab', 'Ctrl']) +
          ''.join(f'<span class="r10-key" aria-label="{n}">{I(ic, 15)}</span>' for n, ic in [('Up', 'arrow-up'), ('Down', 'arrow-down'), ('Left', 'arrow-left'), ('Right', 'arrow-right')]) + '</div>')
    return (f'<div class="fl r10-phone" data-theme="{t.name}" style="background:#0a0b0c">{mb}{rec}'
            f'<div class="r10-phone__body r10-phone__body--flush" style="background:#0a0b0c">{term}</div>{kb}</div>')


# ================================================================= write
SCREENS = [
    # file, builder, board title, page <title>
    ('R10-Home', board_home, '10A · Home: what needs you, the fleet now, what just happened', 'Street Lights · Home'),
    ('R10-Devices', board_devices, '10B · Devices: every device in one table, and who is waiting to join', 'Devices'),
    ('R10-Device', board_device, '10B · One device: health, telemetry and events, details in the rail', 'SL-GW-0141 · Devices'),
    ('R10-Connect', board_connect, '10C · Connect: a terminal on the device, recorded', 'SL-GW-0141 · Terminal'),
    ('R10-Map', board_map, 'Fleet · Map: every device with a position, geofences and what needs you', 'Map'),
    ('R10-Types', board_types, 'Fleet · Types: fields, settings and commands, from types/<name>.toml', 'Types'),
    ('R10-Telemetry', board_telemetry, 'Fleet · Telemetry: one chart, the latest values, the same query as SQL', 'Telemetry'),
    ('R10-Releases', board_releases, 'Fleet · Releases: signed files and how far each has rolled out', 'Releases'),
    ('R10-Release', board_release, 'Fleet · One rollout: rings, failure rate, every device', 'sl-gateway 2.4.1 · Releases'),
    ('R10-Provisioning', board_provisioning, 'Fleet · Provisioning: enrollment groups and certificate authorities', 'Provisioning'),
    ('R10-Cameras', board_cameras, 'Fleet · Cameras: live tiles, who is watching, recordings', 'Cameras'),
    ('R10-Users', board_users, 'Auth · Users: the product’s people, their role, organization and sign-in', 'Users'),
    ('R10-Orgs', board_orgs, 'Auth · Organizations: customer groups, domains, roles in use', 'Organizations'),
    ('R10-Roles', board_roles, 'Auth · Roles and permissions: one matrix of roles by feature actions', 'Roles and permissions'),
    ('R10-Methods', board_methods, 'Auth · Sign-in methods: password, codes, Google and Microsoft, with a preview of the sign-in screen', 'Sign-in methods'),
    ('R10-Signups', board_signups, 'Auth · Sign-ups and sessions: who may join, session length, guessing guards', 'Sign-ups and sessions'),
    ('R10-AuthMessages', board_authmsgs, 'Auth · Messages: sign-in emails and texts, one opened with a preview', 'Auth messages'),
    ('R10-Keys', board_keys, 'Auth · Keys and URLs: auth URL, publishable key, redirect URLs', 'Keys and URLs'),
    ('R10-Providers', board_providers, 'Messages · Providers: email, SMS, WhatsApp and push, main and backup', 'Providers'),
    ('R10-Templates', board_templates, 'Messages · Templates: every template, one previewed in both languages', 'Templates'),
    ('R10-MsgLog', board_msglog, 'Messages · Message log: what was sent, one failure opened in place', 'Message log'),
    ('R10-EmailDomains', board_emaildomains, 'Messages · Email domains: DNS checks, records to fix, senders', 'Email domains'),
    ('R10-McpAllow', board_mcp_allow, 'AI tools · Allow a tool: Claude Code asks to use Floor as you', 'Allow Claude Code'),
    ('R10-McpStates', board_mcp_states, 'AI tools · The other cases: unknown tool, team rule, hosted tool, after you choose', 'Allow an AI tool'),
    ('R10-AiTools', board_ai_tools, 'AI tools · Your connected tools, how to connect one, and the team’s rules', 'AI tools'),
    ('R10-AiTool', board_ai_tool, 'AI tools · One tool: what it did, refused calls, access and disconnect', 'Claude Code · AI tools'),
    ('R10-AdminHome', board_admin_home, 'Admin · Overview: what needs you, the server, teams and revenue', 'Admin · Overview'),
    ('R10-AdminResources', board_admin_resources, 'Admin · Resources: the machine, every service, and who uses it', 'Admin · Resources'),
    ('R10-AdminUsage', board_admin_usage, 'Admin · Usage: every team added up, and what Floor paid others', 'Admin · Usage'),
    ('R10-AdminBilling', board_admin_billing, 'Admin · Billing: revenue, failed payments, invoices, plans (Paddle)', 'Admin · Billing'),
    ('R10-AdminEarly', board_admin_early, 'Admin · Early access: approve or decline, and who can sign up', 'Admin · Early access'),
    ('R10-AdminRequest', board_admin_request, 'Admin · One request: what they told us, checks, approve into a team', 'Hamza Qureshi · Early access'),
    ('R10-AdminUsers', board_admin_users, 'Admin · People: everyone with a Floor account', 'Admin · People'),
    ('R10-AdminUser', board_admin_user, 'Admin · One person: teams, sign-ins, suspend, support access', 'Ahmed Hassan · People'),
    ('R10-AdminTeams', board_admin_teams, 'Admin · Teams: plans, totals, past due and spend caps', 'Admin · Teams'),
    ('R10-AdminTeam', board_admin_team, 'Admin · One team: this month’s bill, projects by name, limits, billing', 'Lahore Transit · Teams'),
    ('R10-TeamUsage', board_team_usage, 'Team · Usage: what the team used against what Paid includes, by line and by project', 'Usage · Lahore Transit'),
    ('R10-TeamBilling', board_team_billing, 'Team · Billing: plan, this period’s bill, spend limit, card and receipts through Paddle', 'Billing · Lahore Transit'),
    ('R10-TeamSpendLimit', board_team_spend_limit, 'Team · Spend limit: set it, see what happens when usage reaches it', 'Spend limit · Lahore Transit'),
    ('R10-TeamGoPaid', board_team_go_paid, 'Team · Go Paid: what changes, a spend limit, and Paddle’s checkout in the page', 'Go Paid · Mehran Farms'),
    ('R10-BillingStates', board_billing_states, 'Team · Billing states: near the caps, 80%, reached, slowed, card declined, the 80% email', 'Billing states'),
    ('R10-Webhooks', board_webhooks, 'Messages · Webhooks: endpoints and deliveries, with retries', 'Webhooks'),
    ('R10-Envs', board_envs, 'Settings · Environments: production and staging, each with its own data', 'Environments'),
    ('R10-Variables', board_variables, 'Settings · Variables and secrets: for deploys and for apps, plain or secret, and what Floor sets', 'Variables and secrets'),
    ('R10-Access', board_access, 'Settings · Sign-in and access: your team and the sign-in clients', 'Sign-in and access'),
    ('R10-Database', board_database, 'Data · Database and key-value: size, biggest tables, key prefixes, backups', 'Database and key-value'),
    ('R10-Files', board_files, 'Data · Files: folders with lifecycle, and a folder open', 'Files'),
    ('R10-Queues', board_queues, 'Data · Queues and schedules: queues, failed jobs, schedules', 'Queues and schedules'),
    ('R10-Logs', board_logs, 'Watch · Logs: filter, volume, one line opened in place', 'Logs'),
    ('R10-Alerts', board_alerts, 'Watch · Alerts: firing now, alert rules, who gets them', 'Alerts'),
    ('R10-Rules', board_rules, 'Watch · Rules: device rules and geofences', 'Rules'),
    ('R10-Rule', board_rule, 'Watch · One rule: flow, firing now, replay test, its file', 'lamp-dark'),
    ('R10-Deploys', board_deploys, '10D · Deploys: live targets and every deploy in one table', 'Deploys'),
    ('R10-Deploy', board_deploy, '10D · One deploy: steps, the log streaming, history in the rail', 'api · Deploys'),
    ('R10-NewProject', board_newproject, '10E · New project: filled in from floor.toml, every field tagged', 'New project'),
    ('R10-Settings', board_settings, '10F · Settings: rows in cards, a history rail, a danger zone', 'General · Settings'),
    ('R10-Command', board_command, '10G · ⌘K: devices, actions and pages in one search', 'Search'),
    ('R10-States', board_states, '10H · States: loading, empty, error, offline, and the SQL menus', 'States'),
    ('R10-Sql', board_sql, '10I · SQL editor: one page, query tabs, Tables and Queries in the header, read only by default', 'SQL editor'),
    ('R10-SqlWrite', board_sql_write, '10J · SQL editor: a write shows the rows it changes before it commits', 'SQL editor'),
    ('R10-SqlAsk', board_sql_ask, '10K · SQL editor with Ask Floor open: the same right column as on every page', 'SQL editor'),
]
PHONES = [
    ('R10-Phone-Home', phone_home, 'Phone · Home', 'Street Lights · Home'),
    ('R10-Phone-Devices', phone_devices, 'Phone · Devices', 'Devices'),
    ('R10-Phone-Connect', phone_connect, 'Phone · Connect, with the keys a phone keyboard lacks', 'Terminal'),
]


def main():
    written = []
    for light in (False, True):
        t = Theme(light)
        for name, fn, title, ptitle in SCREENS:
            f = f'{name}{"-Light" if light else ""}.dc.html'
            body = fn(t)
            open(os.path.join(OUT, f), 'w').write(doc(f'Floor · {ptitle}', body))
            written.append((f, ('Light · ' if light else '') + title, 'page'))
    t = Theme(False)
    for name, fn, title, ptitle in PHONES:
        f = f'{name}.dc.html'
        open(os.path.join(OUT, f), 'w').write(doc(f'Floor · {ptitle}', fn(t), 390, 844))
        written.append((f, title, 'phone'))
    json.dump(written, open('/tmp/r10_written.json', 'w'), indent=1)
    print('wrote', len(written), 'boards')


if __name__ == '__main__':
    main()
