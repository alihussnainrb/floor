"""Round 4 boards: 3A Graphite panes x 3D Studio green, fine-tuned."""
import os

ROOT = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(os.path.dirname(ROOT), 'project')
LOGO = open(os.path.join(ROOT, 'logo.svg')).read()

INK = '#f7f8f8'
TEXT = '#e3e4e6'
SOFT = '#c9ccd1'
MUTED = '#8a8f98'
FAINT = '#62666d'
GREEN = '#4cc38a'
AMBER = '#e2a336'
VIOLET = '#7d87e8'
LINE = 'rgba(255,255,255,.06)'


def head(title):
    return f'''<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>{title}</title>
<script src="./support.js"></script>
</head>
<body>
<x-dc>
<helmet>
<link href="https://fonts.googleapis.com/css2?family=Inter:wght@400;500;600&amp;family=JetBrains+Mono:wght@400;500&amp;display=swap" rel="stylesheet">
<style>
body{{margin:0}}
a{{color:inherit;text-decoration:none}}
button{{font-family:inherit}}
.n{{font-variant-numeric:tabular-nums}}
.mono{{font-family:'JetBrains Mono',ui-monospace,monospace;font-size:11.5px;letter-spacing:0}}
.k{{height:18px;min-width:18px;border-radius:5px;background:rgba(255,255,255,.06);border:1px solid rgba(255,255,255,.05);font-size:11px;color:#9ba0a8;display:inline-flex;align-items:center;justify-content:center;padding:0 4px;box-sizing:border-box}}
</style>
</helmet>
'''


def tail(w=1440, h=900):
    return f'''</x-dc>
<script type="text/x-dc" data-dc-script data-props='{{"$preview":{{"width":{w},"height":{h}}}}}'>
class Component extends DCLogic {{
renderVals() {{ return {{}}; }}
}}
</script>
</body>
</html>
'''


def ic(d, size=16, stroke=MUTED, sw=1.6, fill='none'):
    s = f'stroke="{stroke}" stroke-width="{sw}"' if fill == 'none' else 'stroke="none"'
    return (f'<svg width="{size}" height="{size}" viewBox="0 0 24 24" fill="{fill}" {s} '
            f'stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" style="flex-shrink:0"><path d="{d}"/></svg>')


P = {
    'home': 'M4 10.5 12 4l8 6.5V20H4z',
    'fleet': 'M7 7h10v10H7zM10 3v4M14 3v4M10 17v4M14 17v4M3 10h4M3 14h4M17 10h4M17 14h4',
    'deploys': 'M12 4v11M7.5 10.5 12 15l4.5-4.5M5 20h14',
    'data': 'M5 6c0-1.7 3.1-3 7-3s7 1.3 7 3-3.1 3-7 3-7-1.3-7-3zM5 6v12c0 1.7 3.1 3 7 3s7-1.3 7-3V6M5 12c0 1.7 3.1 3 7 3s7-1.3 7-3',
    'auth': 'M8 11V8a4 4 0 0 1 8 0v3M6 11h12v9H6z',
    'messages': 'M4 5h16v11H9l-5 4z',
    'watch': 'M3 12h4l3-8 4 16 3-8h4',
    'settings': 'M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6zM12 2v3M12 19v3M4.9 4.9l2.1 2.1M17 17l2.1 2.1M2 12h3M19 12h3M4.9 19.1 7 17M17 7l2.1-2.1',
    'spark': 'M12 3l1.9 5.6L19.5 10l-5.6 1.9L12 17.5l-1.9-5.6L4.5 10l5.6-1.4z',
    'docs': 'M4 5c3-1.5 6-1.5 8 0 2-1.5 5-1.5 8 0v14c-3-1.5-6-1.5-8 0-2-1.5-5-1.5-8 0zM12 5v14',
    'panel': 'M4 5h16v14H4zM9.5 5v14',
    'updown': 'm7 15 5 5 5-5M7 9l5-5 5 5',
    'down': 'm6 9 6 6 6-6',
    'right': 'm9 6 6 6-6 6',
    'search': 'M11 4.5a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13zM20 20l-4-4',
    'filter': 'M4 6h16M7 12h10M10 18h4',
    'sliders': 'M4 7h10M18 7h2M4 17h2M10 17h10M16 5v4M8 15v4',
    'plus': 'M12 5v14M5 12h14',
    'expand': 'M14 4h6v6M10 20H4v-6M20 4l-7 7M4 20l7-7',
    'close': 'M6 6l12 12M18 6 6 18',
    'up': 'm6 15 6-6 6 6',
    'reboot': 'M21 12a9 9 0 1 1-3-6.7M21 4v5h-5',
    'term': 'm5 7 4 4-4 4M12 15h7',
    'check': 'M5 12l4 4 10-10',
    'arrow': 'M5 12h14M13 6l6 6-6 6',
    'card': 'M4 7h16v10H4zM8 11h8',
    'sun': 'M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4',
    'grid': 'M4 4h7v7H4zM13 4h7v7h-7zM4 13h7v7H4zM13 13h7v7h-7z',
    'shield': 'M12 3l8 3v6c0 4.5-3.4 8.3-8 9-4.6-.7-8-4.5-8-9V6z',
}


def amber_badge(n):
    return (f'<span class="n" style="margin-left:auto;min-width:18px;height:18px;border-radius:99px;'
            f'background:rgba(226,163,54,.13);color:#e9b45a;font-size:11px;font-weight:500;display:flex;'
            f'align-items:center;justify-content:center;padding:0 5px;box-sizing:border-box">{n}</span>')


def nav_row(label, icon=None, active=False, badge=None, child=False, trail=''):
    bg = 'rgba(255,255,255,.06)' if active else 'transparent'
    fg = INK if active else '#d0d3d8'
    icon_html = ic(P[icon], 16, GREEN if active else MUTED) if icon else ''
    pad = 'padding:0 8px 0 34px' if child else 'padding:0 8px'
    fw = 'font-weight:500;' if active else ''
    b = amber_badge(badge) if badge else trail
    return (f'<a href="#" style="height:30px;display:flex;align-items:center;gap:10px;{pad};margin:0 4px;'
            f'border-radius:7px;background:{bg};color:{fg};{fw}white-space:nowrap">{icon_html}{label}{b}</a>')


def header(hover=False, open_=False):
    pbg = 'rgba(255,255,255,.06)' if (hover or open_) else 'transparent'
    return f'''<div style="height:44px;display:flex;align-items:center;padding:0 4px 0 10px">
      <a href="#" aria-label="Floor, all projects" style="display:flex;align-items:center;height:28px">{LOGO}</a>
      <span style="color:#3a3d43;font-size:16px;font-weight:300;margin:0 5px 0 9px">/</span>
      <button style="height:28px;display:flex;align-items:center;gap:5px;padding:0 6px;margin-left:-2px;border:0;border-radius:7px;background:{pbg};color:#eceef0;font-size:13.5px;font-weight:500;letter-spacing:-.01em;cursor:pointer;white-space:nowrap">Street Lights{ic(P['updown'], 13, '#6b7078', 2)}</button>
      <button aria-label="Collapse the sidebar" style="margin-left:auto;width:28px;height:28px;border:0;border-radius:7px;background:transparent;display:flex;align-items:center;justify-content:center;cursor:pointer">{ic(P['panel'], 15, FAINT, 1.6)}</button>
    </div>'''


SEARCH = f'''<button style="margin:4px 8px 12px;height:32px;display:flex;align-items:center;gap:8px;padding:0 7px 0 10px;border-radius:8px;border:1px solid rgba(76,195,138,.2);background:rgba(76,195,138,.045);color:#a9aeb6;font-size:13px;text-align:left;cursor:pointer">{ic(P['search'], 14, '#a9aeb6', 1.7)}Search or run…<span style="margin-left:auto;display:flex;gap:3px"><span class="k">⌘</span><span class="k">K</span></span></button>'''


def fleet_bars():
    seg = ''.join(f'<span style="flex:1;height:12px;border-radius:2.5px;background:{c}"></span>'
                  for c in ['rgba(76,195,138,.62)'] * 5 + ['rgba(226,163,54,.7)'] * 2)
    return seg


def sidebar(active='overview', head_html=None):
    fleet_open = active == 'devices'
    rows = [nav_row('Overview', 'home', active == 'overview')]
    if fleet_open:
        rows.append(nav_row('Fleet', 'fleet', trail=f'<span style="margin-left:auto;display:flex">{ic(P["down"], 12, FAINT, 2)}</span>'))
        kids = [('Devices', True, '2'), ('Map', False, None), ('Types', False, None), ('Telemetry', False, None),
                ('Releases', False, None), ('Provisioning', False, None), ('Cameras', False, None)]
        rows.append('<div style="position:relative;display:flex;flex-direction:column;gap:1px;margin:1px 0 3px">'
                    '<span style="position:absolute;left:20px;top:4px;bottom:4px;width:1px;background:rgba(255,255,255,.07)"></span>'
                    + ''.join(nav_row(l, None, a, b, child=True) for l, a, b in kids) + '</div>')
    else:
        rows.append(nav_row('Fleet', 'fleet', badge='2'))
    for l, i in [('Deploys', 'deploys'), ('Data', 'data'), ('Auth', 'auth'), ('Messages', 'messages'),
                 ('Watch', 'watch'), ('Settings', 'settings')]:
        rows.append(nav_row(l, i))
    nav = '\n    '.join(rows)
    return f'''<aside style="width:236px;flex-shrink:0;display:flex;flex-direction:column;gap:1px;padding:0 0 2px">
    {head_html or header()}
    {SEARCH}
    {nav}
    <div style="margin-top:auto;display:flex;flex-direction:column;gap:1px">
      <a href="#" style="height:30px;display:flex;align-items:center;gap:10px;padding:0 8px;margin:0 4px;border-radius:7px;color:#d0d3d8">{ic(P['spark'], 15, fill='#9aa4ff')}Ask Floor<span style="margin-left:auto;display:flex;gap:3px"><span class="k">⌘</span><span class="k">J</span></span></a>
      <a href="#" style="height:30px;display:flex;align-items:center;gap:10px;padding:0 8px;margin:0 4px;border-radius:7px;color:{MUTED}">{ic(P['docs'], 15, MUTED)}Docs</a>
      <div style="margin:8px 4px 4px;border:1px solid {LINE};border-radius:10px;background:rgba(255,255,255,.02);padding:10px 10px 9px">
        <div style="display:flex;align-items:center;gap:8px"><span style="width:7px;height:7px;border-radius:99px;background:{GREEN};box-shadow:0 0 0 3px rgba(76,195,138,.15)"></span><span style="color:{TEXT}">production</span><span style="margin-left:auto;display:flex">{ic(P['updown'], 12, FAINT, 2)}</span></div>
        <div style="margin-top:9px;display:flex;gap:3px">{fleet_bars()}</div>
        <div class="n" style="margin-top:7px;font-size:11.5px;color:#6b7078">5 of 7 devices online · 2 waiting</div>
      </div>
      <div style="height:36px;display:flex;align-items:center;gap:9px;padding:0 8px;margin:0 4px"><span style="width:22px;height:22px;border-radius:99px;background:#2b2d31;color:{TEXT};font-size:9.5px;font-weight:600;display:flex;align-items:center;justify-content:center">SK</span><span style="color:{SOFT}">Sara Khan</span><button aria-label="Light theme" style="margin-left:auto;width:26px;height:26px;border:0;border-radius:7px;background:transparent;display:flex;align-items:center;justify-content:center">{ic(P['sun'], 14, FAINT)}</button></div>
    </div>
  </aside>'''


def icon_btn(d, label, size=14):
    return (f'<button aria-label="{label}" style="width:28px;height:28px;border:0;border-radius:7px;background:transparent;'
            f'display:flex;align-items:center;justify-content:center;cursor:pointer">{ic(d, size, MUTED, 1.7)}</button>')


def pill(text, active=False, extra=''):
    if active:
        st = f'background:rgba(255,255,255,.08);border:1px solid rgba(255,255,255,.1);color:{INK};font-weight:500'
    else:
        st = f'border:1px solid rgba(255,255,255,.07);color:#b4b8bf'
    return (f'<span style="height:28px;display:flex;align-items:center;gap:6px;white-space:nowrap;flex-shrink:0;'
            f'padding:0 11px;border-radius:99px;{st}">{text}{extra}</span>')


ROOT_STYLE = ("width:1440px;height:900px;position:relative;display:flex;gap:8px;padding:8px;box-sizing:border-box;"
              "background:#08090a;font-family:Inter,system-ui,sans-serif;font-size:13px;letter-spacing:-.006em;"
              f"color:{TEXT};overflow:hidden;font-feature-settings:'cv11'")


def fleet_board():
    waiting = [('SL-GW-0201', 'ED:2F…F2:60'), ('SL-GW-0202', '8E:41…37:03')]
    online = [('SL-GW-0141', 'Gulberg III', '3.0.11', '2s', True), ('SL-GW-0142', 'Model Town', '3.0.12', '4s', False),
              ('SL-GW-0143', 'DHA Phase 5', '3.0.13', '1s', False), ('SL-GW-0144', 'Johar Town', '3.0.14', '6s', False),
              ('SL-GW-0145', 'Cantt', '3.0.14', '3s', False)]
    ring = f'<span style="width:12px;height:12px;border-radius:99px;border:1.5px solid {AMBER};box-sizing:border-box;flex-shrink:0"></span>'
    dot = f'<span style="width:12px;height:12px;border-radius:99px;display:flex;align-items:center;justify-content:center;flex-shrink:0"><span style="width:8px;height:8px;border-radius:99px;background:{GREEN}"></span></span>'

    def ghead(icon, label, n, action=''):
        return (f'<div style="height:34px;display:flex;align-items:center;gap:8px;padding:0 16px;background:rgba(255,255,255,.02);'
                f'border-bottom:1px solid rgba(255,255,255,.04)">{ic(P["down"], 11, FAINT, 2.4)}{icon}'
                f'<span style="font-weight:500;color:{TEXT}">{label}</span><span class="n" style="color:{FAINT}">{n}</span>{action}</div>')

    rows = ghead(ring, 'Waiting to join', '2',
                 f'<button style="margin-left:auto;height:24px;padding:0 10px;border:1px solid rgba(226,163,54,.28);border-radius:99px;background:rgba(226,163,54,.08);color:#ecc077;font-size:12px;font-weight:500;cursor:pointer">Review 2</button>')
    for i, fp in waiting:
        rows += (f'<div style="height:42px;display:flex;align-items:center;gap:10px;padding:0 16px;border-bottom:1px solid rgba(255,255,255,.035)">'
                 f'{ring}<span style="font-weight:500;color:#f1f2f3;width:94px">{i}</span>'
                 f'<span style="flex:1;min-width:0;color:{FAINT};white-space:nowrap;overflow:hidden">Fingerprint <span class="mono" style="color:#8a8f98">{fp}</span></span>'
                 f'<span class="n" style="width:44px;text-align:right;color:{FAINT};font-size:12px;white-space:nowrap">6 min</span></div>')
    rows += ghead(dot, 'Online', '5')
    for i, site, fw, seen, sel in online:
        bg = 'rgba(255,255,255,.05);box-shadow:inset 2px 0 0 #4cc38a' if sel else 'transparent'
        rows += (f'<div style="height:42px;display:flex;align-items:center;gap:10px;padding:0 16px;border-bottom:1px solid rgba(255,255,255,.035);background:{bg}">'
                 f'{dot}<span style="font-weight:500;color:#f1f2f3;width:94px">{i}</span>'
                 f'<span style="flex:1;min-width:0;color:{MUTED};white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{site}</span>'
                 f'<span class="mono" style="height:20px;display:flex;align-items:center;padding:0 7px;border:1px solid rgba(255,255,255,.08);border-radius:99px;color:#b4b8bf">{fw}</span>'
                 f'<span class="n" style="width:28px;text-align:right;color:{FAINT};font-size:12px">{seen}</span></div>')

    chips = ''.join(pill(f'{l} <span class="n" style="color:{FAINT};font-weight:400">{n}</span>', a)
                    for l, n, a in [('All', '7', True), ('Online', '5', False), ('Waiting', '2', False), ('Offline', '0', False)])

    props = [('Status', 'Online', GREEN), ('Firmware', '3.0.11 → 3.1.0', VIOLET), ('Signal', '−73 dBm, fair', AMBER),
             ('Rollout', 'Ring 1', MUTED), ('Token', 'Renews in 41 min', GREEN)]
    props_html = ''.join(
        f'<div style="display:flex;flex-direction:column;gap:7px"><span style="color:{FAINT};font-size:12px">{l}</span>'
        f'<span class="n" style="height:28px;display:flex;align-items:center;gap:7px;padding:0 10px;border-radius:99px;border:1px solid rgba(255,255,255,.07);'
        f'background:rgba(255,255,255,.025);color:{TEXT};white-space:nowrap"><span style="width:7px;height:7px;border-radius:99px;background:{c}"></span>{v}</span></div>'
        for l, v, c in props)

    acts = [('SK', '#2b2d31', TEXT, 'Sara Khan', 'set brightness to 70%', '12 min ago'),
            ('AI', '#262a52', '#b4bcff', 'Floor agent', 'added this device to Ring 1 for release 3.1.0', '20 min ago'),
            ('GW', '#16301f', '#7fe0ad', 'SL-GW-0141', 'joined with claim code Batch 2612', '26 min ago'),
            ('SK', '#2b2d31', TEXT, 'Sara Khan', 'printed 6 claim codes', '27 min ago')]
    acts_html = ''.join(
        f'<div style="display:flex;align-items:center;gap:10px;height:34px;color:{MUTED}">'
        f'<span style="width:20px;height:20px;border-radius:99px;background:{bg};color:{fg};font-size:8.5px;font-weight:600;display:flex;align-items:center;justify-content:center;flex-shrink:0">{w}</span>'
        f'<span><span style="color:{TEXT};font-weight:500">{name}</span> {t}</span><span style="margin-left:auto;color:{FAINT};font-size:12px" class="n">{when}</span></div>'
        for w, bg, fg, name, t, when in acts)

    tabs = (pill('Overview', True) + pill('Telemetry') + pill('Config') +
            pill(f'Commands <span class="n" style="color:{FAINT}">3</span>'))

    return head('4A · Fleet, list and detail') + f'''<div style="{ROOT_STYLE}">
  {sidebar('devices')}
  <section aria-label="Devices" style="width:420px;flex-shrink:0;border-radius:12px;background:#101112;border:1px solid {LINE};display:flex;flex-direction:column;overflow:hidden">
    <div style="height:48px;flex-shrink:0;display:flex;align-items:center;gap:8px;padding:0 10px 0 16px;border-bottom:1px solid rgba(255,255,255,.05)">
      <span style="font-weight:500;color:{INK};font-size:14px">Devices</span>
      <span style="margin-left:auto;display:flex;gap:2px;align-items:center">{icon_btn(P['search'], 'Search devices')}{icon_btn(P['sliders'], 'Display options')}
      <button aria-label="Add devices" style="margin-left:4px;height:28px;display:flex;align-items:center;gap:6px;padding:0 10px 0 8px;border:1px solid rgba(255,255,255,.08);border-radius:99px;background:rgba(255,255,255,.04);color:{TEXT};font-size:12.5px;cursor:pointer">{ic(P['plus'], 13, SOFT, 1.8)}Add</button></span>
    </div>
    <div style="height:46px;flex-shrink:0;display:flex;align-items:center;gap:6px;padding:0 16px;border-bottom:1px solid rgba(255,255,255,.05)">{chips}</div>
    {rows}
    <div style="margin-top:auto;padding:12px 16px;border-top:1px solid rgba(255,255,255,.05);display:flex;align-items:center;gap:8px;color:{FAINT};font-size:12px"><span style="width:6px;height:6px;border-radius:99px;background:{GREEN}"></span>Live over MQTT · updated 2 s ago</div>
  </section>
  <section aria-label="SL-GW-0141" style="flex:1;min-width:0;border-radius:12px;background:#101112;border:1px solid {LINE};display:flex;flex-direction:column;overflow:hidden;position:relative">
    <div style="height:48px;flex-shrink:0;display:flex;align-items:center;gap:8px;padding:0 10px 0 18px;border-bottom:1px solid rgba(255,255,255,.05)">
      <span style="color:{MUTED}">Devices</span>{ic(P['right'], 12, FAINT, 2)}<span style="color:{TEXT};font-weight:500">SL-GW-0141</span>
      <span style="margin-left:auto;display:flex;gap:2px;align-items:center"><span class="n" style="color:{FAINT};font-size:12px;margin-right:4px">1 of 5</span>{icon_btn(P['up'], 'Previous device')}{icon_btn(P['down'], 'Next device')}<span style="width:1px;height:16px;background:rgba(255,255,255,.08);margin:0 4px"></span>{icon_btn(P['expand'], 'Full page')}{icon_btn(P['close'], 'Close')}</span>
    </div>
    <div style="padding:26px 32px 0;display:flex;flex-direction:column;gap:20px">
      <div style="display:flex;align-items:flex-start;gap:12px">
        <div style="min-width:0">
          <h1 style="margin:0;font-size:24px;font-weight:600;letter-spacing:-.022em;color:{INK}">SL-GW-0141</h1>
          <div style="margin-top:7px;display:flex;align-items:center;gap:8px;color:{MUTED};white-space:nowrap"><span style="color:{SOFT}">Gulberg III, Lahore</span><span style="color:#3a3d43">·</span><span class="mono" style="color:{MUTED}">sl-gateway</span><span style="color:#3a3d43">·</span><span class="mono" style="color:{FAINT}">sl/SL-GW-0141/#</span></div>
        </div>
        <div style="margin-left:auto;display:flex;gap:6px;align-items:center;flex-shrink:0">
          <button aria-label="Reboot" title="Reboot" style="width:30px;height:30px;border-radius:99px;border:1px solid rgba(255,255,255,.08);background:transparent;display:flex;align-items:center;justify-content:center;cursor:pointer">{ic(P['reboot'], 13, SOFT, 1.7)}</button>
          <button style="height:30px;display:flex;align-items:center;gap:7px;padding:0 12px;border-radius:99px;border:1px solid rgba(255,255,255,.08);background:transparent;color:{TEXT};font-size:13px;cursor:pointer">{ic(P['spark'], 13, fill='#9aa4ff')}Ask agent</button>
          <button style="height:30px;display:flex;align-items:center;gap:7px;padding:0 10px 0 12px;border-radius:99px;border:0;background:{GREEN};color:#04140b;font-size:13px;font-weight:500;cursor:pointer;box-shadow:inset 0 1px 0 rgba(255,255,255,.25)">{ic(P['term'], 13, '#04140b', 1.9)}Send command{ic(P['down'], 11, '#04140b', 2.4)}</button>
        </div>
      </div>
      <div style="display:flex;gap:22px">{props_html}</div>
      <div style="display:flex;gap:6px;padding-bottom:14px;border-bottom:1px solid rgba(255,255,255,.05)">{tabs}</div>
      <p style="margin:0;color:{SOFT};font-size:14px;line-height:1.6;max-width:640px">Reports every 10 seconds. Dims to 70% at 11:00 pm and takes release 3.1.0 with Ring 1 tomorrow at 2:00 am, your time.</p>
      <div style="display:grid;grid-template-columns:minmax(0,1fr) minmax(0,1fr);border:1px solid rgba(255,255,255,.07);border-radius:12px;overflow:hidden">
        <div style="padding:14px 16px;border-right:1px solid {LINE}">
          <div style="display:flex;align-items:baseline;gap:8px"><span style="font-weight:500;color:{TEXT}">Light level</span><span style="color:{FAINT};font-size:12px">lux, 24 h</span><span class="n" style="margin-left:auto;font-size:18px;font-weight:500;color:{INK}">12</span></div>
          <svg width="100%" height="92" viewBox="0 0 300 92" preserveAspectRatio="none" style="margin-top:10px;display:block" aria-hidden="true"><defs><linearGradient id="ga" x1="0" x2="0" y1="0" y2="1"><stop offset="0" stop-color="#4cc38a" stop-opacity=".22"/><stop offset="1" stop-color="#4cc38a" stop-opacity="0"/></linearGradient></defs><path d="M0 46H300" stroke="rgba(255,255,255,.04)"/><path d="M0 80 C30 80 40 78 60 76 S90 28 120 20 S170 14 190 22 S220 72 250 78 S290 80 300 80 L300 92 L0 92Z" fill="url(#ga)"/><path d="M0 80 C30 80 40 78 60 76 S90 28 120 20 S170 14 190 22 S220 72 250 78 S290 80 300 80" fill="none" stroke="#4cc38a" stroke-width="1.6"/></svg>
          <div class="n" style="display:flex;justify-content:space-between;font-size:11px;color:{FAINT};margin-top:6px"><span>00:00</span><span>12:00</span><span>now</span></div>
        </div>
        <div style="padding:14px 16px">
          <div style="display:flex;align-items:baseline;gap:8px"><span style="font-weight:500;color:{TEXT}">Signal</span><span style="color:{FAINT};font-size:12px">dBm, 24 h</span><span class="n" style="margin-left:auto;font-size:18px;font-weight:500;color:{INK}">−73</span></div>
          <svg width="100%" height="92" viewBox="0 0 300 92" preserveAspectRatio="none" style="margin-top:10px;display:block" aria-hidden="true"><path d="M0 46H300" stroke="rgba(255,255,255,.04)"/><path d="M0 48 C20 44 30 54 50 50 S80 38 100 42 S130 56 150 48 S180 34 200 40 S230 52 250 46 S280 38 300 42" fill="none" stroke="#7d87e8" stroke-width="1.6"/><path d="M0 70 L300 70" stroke="rgba(226,163,54,.35)" stroke-dasharray="3 4"/></svg>
          <div class="n" style="display:flex;justify-content:space-between;font-size:11px;color:{FAINT};margin-top:6px"><span>00:00</span><span>12:00</span><span>now</span></div>
        </div>
      </div>
      <div style="display:flex;flex-direction:column">
        <div style="display:flex;align-items:center;margin-bottom:4px"><span style="font-weight:500;color:{TEXT}">Activity</span><span style="margin-left:auto;color:{FAINT};font-size:12px">Your time</span></div>
        {acts_html}
      </div>
    </div>
  </section>
</div>
''' + tail()


def overview_board():
    kpis = [('Devices online', '5', 'of 7', GREEN, 'M0 24 L40 24 L80 22 L120 22 L160 14 L200 14'),
            ('Messages', '1.2k', '/ min', GREEN, 'M0 26 C30 24 50 18 80 16 S140 22 160 12 S190 8 200 9'),
            ('API p95', '38', 'ms', VIOLET, 'M0 18 C20 16 40 20 60 18 S100 14 120 17 S170 19 200 16'),
            ('Jobs queued', '3', 'next at 11 pm', AMBER, 'M0 28 L50 28 L60 20 L110 20 L120 24 L200 24')]
    kpi_html = ''.join(
        f'<div style="border:1px solid {LINE};border-radius:12px;background:rgba(255,255,255,.015);padding:14px 16px 10px">'
        f'<div style="display:flex;align-items:center;gap:8px;color:{MUTED}"><span style="width:6px;height:6px;border-radius:99px;background:{c}"></span>{l}</div>'
        f'<div style="margin-top:8px;display:flex;align-items:baseline;gap:6px"><span class="n" style="font-size:24px;font-weight:600;letter-spacing:-.02em;color:{INK}">{v}</span><span style="color:{FAINT}">{u}</span></div>'
        f'<svg width="100%" height="34" viewBox="0 0 200 34" preserveAspectRatio="none" style="margin-top:6px;display:block" aria-hidden="true"><path d="{d}" fill="none" stroke="{c}" stroke-width="1.5"/></svg></div>'
        for l, v, u, c, d in kpis)
    services = [('Database', 'Postgres 17 · 182 MB', GREEN), ('Realtime', '38 connections', GREEN),
                ('Device gateway', '5 MQTT sessions', GREEN), ('Jobs', '3 queued', GREEN),
                ('Blob storage', 'Answering on :3900', GREEN), ('Email relay', 'Answering on :587', GREEN)]
    svc_html = ''.join(
        f'<div style="height:34px;display:flex;align-items:center;gap:9px;border-bottom:1px solid rgba(255,255,255,.035)"><span style="width:7px;height:7px;border-radius:99px;background:{c}"></span>'
        f'<span style="color:{TEXT}">{l}</span><span class="n" style="margin-left:auto;font-size:12px;color:#7b8088">{s}</span></div>' for l, s, c in services)
    deploys = [('a41c9e2', 'Dim schedule moves to 11:00 pm', '12 min', GREEN), ('7d02b18', 'Add brightness rule for Model Town', '3 h', GREEN),
               ('e9f3310', 'Gateway function: retry on QoS 1', 'yesterday', GREEN), ('52ab7c0', 'Migration: lamps.last_lux column', '2 days', AMBER),
               ('0f4e6a9', 'Realtime channel for lamp status', 'Dec 5', GREEN), ('1c88d04', 'First deploy', 'Dec 4', GREEN)]
    dep_html = ''.join(
        f'<div style="height:40px;display:flex;align-items:center;gap:10px;border-bottom:1px solid rgba(255,255,255,.035)"><span style="width:7px;height:7px;border-radius:99px;background:{c}"></span>'
        f'<span class="mono" style="color:#9ba0a8;width:62px">{s}</span><span style="color:{TEXT};flex:1;min-width:0;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{m}</span><span style="color:{FAINT};font-size:12px">{t}</span></div>'
        for s, m, t, c in deploys)
    acts = [('GW', '#16301f', '#7fe0ad', 'SL-GW-0201', 'asked to join with Batch 2612', '6:12 pm'),
            ('SK', '#2b2d31', TEXT, 'Sara Khan', 'set brightness to 70%', '6:06 pm'),
            ('AI', '#262a52', '#b4bcff', 'Floor agent', 'planned 3.1.0 for Ring 1', '5:58 pm'),
            ('SK', '#2b2d31', TEXT, 'Sara Khan', 'printed 6 claim codes', '5:51 pm'),
            ('GW', '#16301f', '#7fe0ad', 'SL-GW-0145', 'came back online', '5:40 pm'),
            ('AR', '#1f2236', '#b4bcff', 'Ahmed Raza', 'rotated the service key', '4:15 pm')]
    act_html = ''.join(
        f'<div style="height:40px;display:flex;align-items:center;gap:10px;border-bottom:1px solid rgba(255,255,255,.035);color:#7b8088">'
        f'<span style="width:20px;height:20px;border-radius:99px;background:{bg};color:{fg};font-size:8.5px;font-weight:600;display:flex;align-items:center;justify-content:center;flex-shrink:0">{w}</span>'
        f'<span style="flex:1;min-width:0;white-space:nowrap;overflow:hidden;text-overflow:ellipsis"><span style="color:{TEXT}">{n}</span> {t}</span><span class="n" style="font-size:12px">{when}</span></div>'
        for w, bg, fg, n, t, when in acts)

    plain = ('transparent', 'transparent', 'rgba(255,255,255,.05)', '#aab0b8')
    groups = [('Best match', [
        ('Let in SL-GW-0201 and SL-GW-0202', 'Fleet · waiting 6 min · fingerprints match Batch 2612', 'check', ['↵'],
         ('rgba(76,195,138,.08)', 'rgba(76,195,138,.24)', 'rgba(76,195,138,.16)', '#6fe0ac')),
        ('Let in SL-GW-0201 only', 'Gulberg III · first seen 6:12 pm your time', 'check', [], plain)]),
        ('Ask the agent', [
            ('Let in every gateway from Batch 2612 as it arrives', 'Writes an auto-approve rule for you to review first', 'spark', ['tab'],
             ('transparent', 'transparent', 'rgba(125,135,232,.14)', '#a7afff'))]),
        ('Go to', [('Fleet › Devices › Waiting to join', '2 devices', 'arrow', [], plain),
                   ('Provisioning › Claim codes', '6 printed · 4 unused', 'card', [], plain)])]
    menu = ''
    for g, items in groups:
        menu += f'<div style="height:28px;display:flex;align-items:center;padding:0 10px;font-size:12px;color:{FAINT};font-weight:500">{g}</div>'
        for t, s, icon, keys, (bg, bd, ib, icc) in items:
            fill = icc if icon == 'spark' else 'none'
            kk = ''.join(f'<span class="k" style="height:20px;min-width:20px">{k}</span>' for k in keys)
            menu += (f'<div style="height:46px;display:flex;align-items:center;gap:12px;padding:0 10px;border-radius:9px;background:{bg};border:1px solid {bd}">'
                     f'<span style="width:28px;height:28px;border-radius:8px;background:{ib};display:flex;align-items:center;justify-content:center;flex-shrink:0">{ic(P[icon], 15, icc, 1.8, fill)}</span>'
                     f'<span style="display:flex;flex-direction:column;gap:2px;min-width:0"><span style="color:{INK}">{t}</span><span style="font-size:12px;color:#7b8088;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{s}</span></span>'
                     f'<span style="margin-left:auto;display:flex;gap:4px;flex-shrink:0">{kk}</span></div>')

    tabs = pill('Health', True) + pill('Usage') + pill('Keys')
    return head('4B · Overview with the command menu') + f'''<div style="{ROOT_STYLE}">
  {sidebar('overview')}
  <section aria-label="Overview" style="flex:1;min-width:0;border-radius:12px;background:#101112;border:1px solid {LINE};display:flex;flex-direction:column;overflow:hidden;position:relative">
    <div style="height:52px;flex-shrink:0;display:flex;align-items:center;gap:6px;padding:0 12px 0 20px;border-bottom:1px solid rgba(255,255,255,.05)">
      <span style="font-weight:500;color:{INK};font-size:14px;margin-right:10px">Overview</span>{tabs}
      <span style="margin-left:auto;height:28px;display:flex;align-items:center;gap:6px;padding:0 11px;border-radius:99px;border:1px solid rgba(255,255,255,.07);color:{SOFT}">Last 24 h{ic(P['down'], 11, FAINT, 2.4)}</span>
      <span style="height:28px;display:flex;align-items:center;gap:6px;padding:0 12px;border-radius:99px;background:{GREEN};color:#04140b;font-weight:500;box-shadow:inset 0 1px 0 rgba(255,255,255,.25)">Deploy</span>
    </div>
    <div style="padding:20px 20px 0;display:flex;flex-direction:column;gap:12px">
      <div style="display:grid;grid-template-columns:repeat(4,minmax(0,1fr));gap:12px">{kpi_html}</div>
      <div style="display:grid;grid-template-columns:minmax(0,1.6fr) minmax(0,1fr);gap:12px">
        <div style="border:1px solid {LINE};border-radius:12px;background:rgba(255,255,255,.015);padding:16px">
          <div style="display:flex;align-items:center;gap:8px"><span style="font-weight:500;color:{INK}">Traffic</span><span style="color:{FAINT}">MQTT and HTTP</span></div>
          <svg width="100%" height="230" viewBox="0 0 600 230" preserveAspectRatio="none" style="margin-top:12px;display:block" aria-hidden="true"><defs><linearGradient id="cg" x1="0" x2="0" y1="0" y2="1"><stop offset="0" stop-color="#4cc38a" stop-opacity=".2"/><stop offset="1" stop-color="#4cc38a" stop-opacity="0"/></linearGradient></defs><path d="M0 55H600M0 110H600M0 165H600" stroke="rgba(255,255,255,.04)"/><path d="M0 160 C40 158 60 150 90 140 S150 100 190 94 S250 106 290 100 S350 60 390 52 S460 48 500 70 S560 86 600 80 L600 230 L0 230Z" fill="url(#cg)"/><path d="M0 160 C40 158 60 150 90 140 S150 100 190 94 S250 106 290 100 S350 60 390 52 S460 48 500 70 S560 86 600 80" fill="none" stroke="#4cc38a" stroke-width="1.8"/><path d="M0 190 C50 188 80 184 120 180 S200 166 240 168 S320 176 360 162 S440 150 480 158 S560 166 600 160" fill="none" stroke="#7d87e8" stroke-width="1.5"/></svg>
        </div>
        <div style="border:1px solid {LINE};border-radius:12px;background:rgba(255,255,255,.015);padding:16px;display:flex;flex-direction:column">
          <span style="font-weight:500;color:{INK};margin-bottom:6px">Services</span>{svc_html}
        </div>
      </div>
      <div style="display:grid;grid-template-columns:minmax(0,1fr) minmax(0,1fr);gap:12px">
        <div style="border:1px solid {LINE};border-radius:12px;background:rgba(255,255,255,.015);padding:14px 16px">
          <div style="display:flex;align-items:center;margin-bottom:4px"><span style="font-weight:500;color:{INK}">Recent deploys</span><span style="margin-left:auto;color:{FAINT};font-size:12px">View all</span></div>{dep_html}
        </div>
        <div style="border:1px solid {LINE};border-radius:12px;background:rgba(255,255,255,.015);padding:14px 16px">
          <div style="display:flex;align-items:center;margin-bottom:4px"><span style="font-weight:500;color:{INK}">Activity</span><span style="margin-left:auto;color:{FAINT};font-size:12px">Your time</span></div>{act_html}
        </div>
      </div>
    </div>
  </section>
  <div style="position:absolute;inset:0;background:rgba(4,5,6,.55)"></div>
  <div role="dialog" aria-label="Command menu" style="position:absolute;left:50%;top:116px;transform:translateX(-50%);margin-left:122px;width:660px;border-radius:14px;background:#17181a;border:1px solid rgba(255,255,255,.09);box-shadow:0 0 0 1px rgba(0,0,0,.4),0 30px 80px -20px rgba(0,0,0,.8),0 0 120px -40px rgba(76,195,138,.35);overflow:hidden">
    <div style="height:56px;display:flex;align-items:center;gap:12px;padding:0 18px;border-bottom:1px solid {LINE}">
      <span style="height:24px;display:flex;align-items:center;padding:0 8px;border-radius:6px;background:rgba(76,195,138,.12);color:#6fe0ac;font-size:12px;font-weight:500">Street Lights</span>
      <span style="font-size:16px;color:{INK}">let in<span style="display:inline-block;width:1.5px;height:18px;background:{GREEN};vertical-align:-3px;margin-left:1px"></span></span>
      <span class="k" style="margin-left:auto">esc</span>
    </div>
    <div style="padding:8px">{menu}</div>
    <div style="height:40px;display:flex;align-items:center;gap:16px;padding:0 18px;border-top:1px solid {LINE};font-size:12px;color:{FAINT}">
      <span style="display:flex;align-items:center;gap:6px"><span class="k">↵</span>Run</span>
      <span style="display:flex;align-items:center;gap:6px"><span class="k">↑↓</span>Move</span>
      <span style="display:flex;align-items:center;gap:6px"><span class="k">tab</span>Ask the agent instead</span>
      <span style="margin-left:auto">Every action here is also an API call you can copy</span>
    </div>
  </div>
</div>
''' + tail()


def sidebar_board():
    def frag(hover=False, open_=False):
        rows = nav_row('Overview', 'home', True) + nav_row('Fleet', 'fleet', badge='2') + nav_row('Deploys', 'deploys') + nav_row('Data', 'data')
        menu = ''
        if open_:
            teams = [('Yarrel', 'YA', '#3b3e44', [('SL', 'linear-gradient(140deg,#f08a4b,#d9622b)', 'Street Lights', 'production', True),
                                                 ('WM', 'linear-gradient(140deg,#5b8def,#3a63c9)', 'Water Meters', 'production', False)]),
                     ('Lahore Transit', 'LT', '#3b3e44', [('CC', 'linear-gradient(140deg,#35b9a5,#1f8a7a)', 'Cold Chain', 'staging', False)])]
            items = ''
            for team, tt, tbg, projs in teams:
                items += (f'<div style="height:26px;display:flex;align-items:center;gap:7px;padding:0 8px;margin-top:2px;font-size:11.5px;color:{FAINT};font-weight:500">'
                          f'<span style="width:14px;height:14px;border-radius:4px;background:rgba(255,255,255,.08);color:{MUTED};font-size:7px;font-weight:600;display:flex;align-items:center;justify-content:center">{tt}</span>{team}'
                          f'<span style="margin-left:auto;color:{FAINT}">{len(projs)}</span></div>')
                items += ''.join(
                    f'<div style="height:32px;display:flex;align-items:center;gap:9px;padding:0 8px;border-radius:7px;background:{"rgba(255,255,255,.06)" if cur else "transparent"}">'
                    f'<span style="width:18px;height:18px;border-radius:5px;background:{g};color:#fff;font-size:8.5px;font-weight:600;display:flex;align-items:center;justify-content:center">{t}</span>'
                    f'<span style="color:{INK if cur else TEXT}">{n}</span><span style="color:{FAINT};font-size:11.5px">{e}</span>'
                    f'<span style="margin-left:auto;display:flex">{ic(P["check"], 13, GREEN, 2) if cur else ""}</span></div>'
                    for t, g, n, e, cur in projs)
            def mi(icon, label, k=''):
                return (f'<div style="height:30px;display:flex;align-items:center;gap:9px;padding:0 8px;border-radius:7px;color:{SOFT}">'
                        f'{ic(P[icon], 14, MUTED)}{label}<span style="margin-left:auto;display:flex;gap:3px">{k}</span></div>')
            menu = f'''<div style="position:absolute;left:10px;top:42px;width:224px;border-radius:11px;background:#17181a;border:1px solid rgba(255,255,255,.09);box-shadow:0 18px 50px -12px rgba(0,0,0,.75);padding:6px;z-index:2">
          <div style="height:30px;display:flex;align-items:center;gap:8px;padding:0 8px;color:{FAINT};border-bottom:1px solid {LINE};margin:-2px -6px 6px;padding-left:14px">{ic(P['search'], 13, FAINT, 1.7)}Find a project…</div>
          {items}
          <div style="height:1px;background:{LINE};margin:6px 2px"></div>
          {mi('grid', 'All projects', '<span class="k">G</span><span class="k">F</span>')}
          {mi('plus', 'New project')}
          <div style="height:1px;background:{LINE};margin:6px 2px"></div>
          {mi('shield', 'Admin')}
        </div>'''
        return f'''<div style="position:relative;width:236px;display:flex;flex-direction:column;gap:1px;padding-top:2px">{header(hover, open_)}{SEARCH}{rows}{menu}</div>'''

    def col(caption, body, note):
        return f'''<div style="display:flex;flex-direction:column;gap:18px">
      <div style="display:flex;flex-direction:column;gap:4px"><span style="color:{TEXT};font-size:15px;font-weight:500">{caption}</span><span style="color:{MUTED};font-size:13px;max-width:380px;line-height:1.5">{note}</span></div>
      <div style="width:430px;height:640px;border-radius:14px;border:1px solid {LINE};background:#08090a;overflow:hidden;position:relative">
        <div style="position:absolute;left:14px;top:14px;transform:scale(1.7);transform-origin:top left">{body}</div>
      </div>
    </div>'''

    return head('4C · Sidebar top, up close') + f'''<div style="{ROOT_STYLE};flex-direction:column;gap:32px;padding:56px 40px;background:#0b0c0d">
  <div style="display:flex;align-items:center;gap:14px">{LOGO.replace('width="54.2" height="17"', 'width="86.9" height="27.3"')}<span style="color:#3a3d43;font-size:22px">/</span><span style="color:{TEXT};font-size:20px;font-weight:500;letter-spacing:-.015em">The sidebar's top, in one row</span></div>
  <div style="display:flex;gap:28px">
    {col('Resting', frag(), 'The logo, a quiet slash and the project share one 44 px row. Search sits right under it, green only as a hint.')}
    {col('Hover on the project', frag(hover=True), 'The project name is the switcher. A soft pill shows it is clickable; the logo still goes to all projects.')}
    {col('Switcher open', frag(open_=True), 'Projects grouped by team, each with its tile and environment. Then all projects, a new project and, for operators, Admin.')}
  </div>
</div>
''' + tail()


import re

FOREST = [
    ("inset 0 1px 0 rgba(255,255,255,.25)", "@@HI@@"),
    ("background:#4cc38a;color:#04140b", "background:#2b6a3f;color:#ffffff"),
    ("#04140b", "#ffffff"),
    ("#4cc38a", "#4f9e6a"),
    ("rgba(76,195,138,", "rgba(79,158,106,"),
    ("#6fe0ac", "#86c79b"),
    ("#7fe0ad", "#86c79b"),
]

LIGHT = [
    ('fill="#F2F4F7"', 'fill="#14171C"'), ('fill="#4CC38A"', 'fill="#2B6A3F"'),
    ("#08090a", "#f3f4f5"), ("#0b0c0d", "#f3f4f5"), ("#101112", "#ffffff"), ("#17181a", "#ffffff"),
    ("#f7f8f8", "#111214"), ("#f1f2f3", "#16171a"), ("#eceef0", "#16171a"),
    ("#e3e4e6", "#2a2c30"), ("#d0d3d8", "#3b3e44"), ("#c9ccd1", "#45484f"), ("#b4b8bf", "#55585f"),
    ("#a9aeb6", "#5d6168"), ("#aab0b8", "#5d6168"), ("#9ba0a8", "#6b6f76"), ("#8a8f98", "#6b6f76"),
    ("#7b8088", "#7b7f86"), ("#6b7078", "#8a8e95"), ("#62666d", "#9a9ea5"), ("#3a3d43", "#c6c9ce"),
    ("#2b2d31", "#e7e8ea"), ("#262a52", "#e6e8fb"), ("#b4bcff", "#4b55c8"), ("#16301f", "#e1f0e6"),
    ("#86c79b", "#2b6a3f"), ("#1f2236", "#e8e9f5"), ("#e9b45a", "#9a5d07"), ("#ecc077", "#9a5d07"),
    ("#9aa4ff", "#5e6ad2"), ("#a7afff", "#5e6ad2"), ("#4f9e6a", "#2f8a4f"),
    ("rgba(4,5,6,.55)", "rgba(15,17,20,.22)"),
]


def forest(html):
    for a, b in FOREST:
        html = html.replace(a, b)
    return html.replace("@@HI@@", "inset 0 1px 0 rgba(255,255,255,.22)")


def light(html):
    html = forest(html).replace("inset 0 1px 0 rgba(255,255,255,.22)", "@@HI@@")
    for a, b in LIGHT:
        html = html.replace(a, b)
    html = re.sub(r"rgba\(255,255,255,(\.?\d*)\)", lambda m: f"rgba(15,17,20,{m.group(1)})", html)
    html = re.sub(r"rgba\(0,0,0,(\.?\d+)\)", lambda m: f"rgba(15,17,20,{float(m.group(1)) * 0.22:.3f})", html)
    return html.replace("@@HI@@", "inset 0 1px 0 rgba(255,255,255,.22)")


if __name__ == '__main__':
    boards = {'R4-Fleet': fleet_board(), 'R4-Overview': overview_board(), 'R4-Sidebar': sidebar_board()}
    for name, html in boards.items():
        open(os.path.join(OUT, name + '.dc.html'), 'w').write(forest(html))
        lt = light(html).replace('<title>4A ', '<title>4A light ').replace('<title>4B ', '<title>4B light ').replace('<title>4C ', '<title>4C light ')
        open(os.path.join(OUT, name + '-Light.dc.html'), 'w').write(lt)
    print('ok')
