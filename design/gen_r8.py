"""Round 8: Floor Connect, remote access to devices (shell, MCU console, ports, files, sessions, access)."""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from gen_r4 import FAINT, GREEN, INK, LINE, MUTED, OUT, P, SEARCH, SOFT, TEXT, AMBER, forest, ic, light, nav_row  # noqa: E402
from gen_r5 import ORANGE, TEAM, board, popover, tile, SEP  # noqa: E402
from gen_r6 import (  # noqa: E402
    RED, avatar, badge, btn, chip, env_card, foot, icon_tile, kv, label, page_title, panel, seg, stat, team_head, toggle, utabs, pane, halo,
)

P.update({
    'folder': 'M3 6.5h6l2 2h10V19H3z',
    'file': 'M6 3h8l4 4v14H6zM14 3v4h4',
    'upload': 'M12 16V4M7 9l5-5 5 5M4 20h16',
    'download': 'M12 4v12M7 11l5 5 5-5M4 20h16',
    'play': 'M8 5v14l11-7z',
    'plug': 'M9 3v5M15 3v5M7 8h10v4a5 5 0 0 1-10 0zM12 17v4',
    'key': 'M15.5 3a5.5 5.5 0 1 0 0 11 5.5 5.5 0 0 0 0-11zM11.6 12.4 3 21M6 18l2.5 2.5M8.5 15.5 11 18',
    'cpu': 'M7 7h10v10H7zM10 3v4M14 3v4M10 17v4M14 17v4M3 10h4M3 14h4M17 10h4M17 14h4',
    'clock': 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 7v5l3 2',
    'copy': 'M9 9h11v11H9zM5 15V4h11',
    'power': 'M12 3v9M6.3 7.5a8 8 0 1 0 11.4 0',
    'pause': 'M8 5v14M16 5v14',
    'bell': 'M6 16v-5a6 6 0 0 1 12 0v5l2 2H4zM10 20.5h4',
    'eye': 'M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12zM12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6z',
    'wifi': 'M5 12.5a10 10 0 0 1 14 0M8.5 16a5 5 0 0 1 7 0M2 9a15 15 0 0 1 20 0M12 19.5h.01',
    'refresh': 'M20 12a8 8 0 1 1-2.3-5.7M20 4v5h-5',
    'route': 'M6 19a2 2 0 1 0 0-4 2 2 0 0 0 0 4zM18 9a2 2 0 1 0 0-4 2 2 0 0 0 0 4zM6 15V9a4 4 0 0 1 4-4h6M18 9v6a4 4 0 0 1-4 4H8',
})

# The terminal stays dark in both themes, so it uses its own hex colours that the light pass leaves alone.
T_BG, T_BAR, T_LINE = '#0b0c0e', '#131417', '#202226'
T_FG, T_DIM, T_GRN, T_AMB, T_RED, T_BLU, T_VIO = '#d5d8dd', '#757b84', '#7ad69f', '#e6b35f', '#f07178', '#82aaff', '#b9a4ff'

SL = ('SL', ORANGE, 'Street Lights')


def side(active='Devices', env='fleet'):
    rows = ''.join(nav_row(l, i, active == l) for l, i in [('Overview', 'home'), ('Deploys', 'deploys'), ('Data', 'data'), ('Auth', 'auth'), ('Messages', 'messages'), ('Watch', 'watch')])
    rows += label('Fleet')
    for m, icon, b in [('Devices', 'fleet', '2'), ('Releases', 'release', None), ('Cameras', 'camera', None)]:
        rows += nav_row(m, icon, active == m, b)
    rows += label('Project', 10)
    rows += nav_row('Settings', 'settings', active == 'Settings')
    if active == 'Settings':
        kids = [('General', False), ('Environments', False), ('Variables and secrets', False), ('Sign-in and access', False), ('Device access', True)]
        rows += ('<div style="position:relative;display:flex;flex-direction:column;gap:1px;margin:1px 0 3px">'
                 '<span style="position:absolute;left:20px;top:4px;bottom:4px;width:1px;background:rgba(255,255,255,.07)"></span>'
                 + ''.join(nav_row(l, None, a, child=True) for l, a in kids) + '</div>')
    return f'''<aside style="width:236px;flex-shrink:0;display:flex;flex-direction:column;gap:1px;padding:0 0 2px">
    {team_head('YA', TEAM, 'Yarrel', 'Self-hosted')}
    {SEARCH}
    {rows}
    {foot(env_card(env))}
  </aside>'''


def t(color, text, bold=False):
    return f'<span style="color:{color};{"font-weight:500" if bold else ""}">{text}</span>'


def prompt(cmd, host='sl-gw-0141'):
    return f'{t(T_GRN, "floor@" + host, True)}{t(T_DIM, ":")}{t(T_BLU, "~")}{t(T_DIM, "$")} {t(T_FG, cmd)}'


def terminal(lines, tabs, right, h=None, cursor=True, foot_html=''):
    tab_html = ''.join(
        f'<span style="height:30px;display:flex;align-items:center;gap:7px;padding:0 12px;border-radius:7px 7px 0 0;'
        f'{"background:" + T_BG + ";color:" + T_FG if on else "color:" + T_DIM}">{ic(P["term"], 12, T_GRN if on else T_DIM, 2)}{name}'
        f'{ic(P["close"], 10, T_DIM, 2) if on else ""}</span>' for name, on in tabs)
    cur = f'<span style="display:inline-block;width:8px;height:15px;background:{T_FG};vertical-align:-3px;margin-left:1px"></span>' if cursor else ''
    body = '<br>'.join(lines) + cur
    hh = f'height:{h}px;' if h else 'flex:1;'
    return f'''<div style="{hh}min-height:0;display:flex;flex-direction:column;border-radius:12px;overflow:hidden;background:{T_BG};border:1px solid {T_LINE};box-shadow:0 1px 2px rgba(0,0,0,.25)">
      <div style="height:38px;flex-shrink:0;display:flex;align-items:flex-end;gap:2px;padding:0 10px 0 8px;background:{T_BAR};border-bottom:1px solid {T_LINE}">
        {tab_html}<span style="height:30px;width:26px;display:flex;align-items:center;justify-content:center">{ic(P["plus"], 12, T_DIM, 2)}</span>
        <span style="margin-left:auto;height:38px;display:flex;align-items:center;gap:14px;font-size:12px;color:{T_DIM}">{right}</span>
      </div>
      <div class="mono" style="flex:1;min-height:0;overflow:hidden;padding:14px 16px;font-size:12.5px;line-height:1.72;color:{T_FG};white-space:pre">{body}</div>
      {foot_html}
    </div>'''


def dev_header(name, kind, meta, icon='server', color=GREEN, right=''):
    return (f'<div style="display:flex;align-items:center;gap:14px">{icon_tile(icon, color, 40)}'
            f'<div style="display:flex;flex-direction:column;gap:4px;min-width:0"><div style="display:flex;align-items:center;gap:10px">'
            f'<span class="mono" style="color:{INK};font-size:19px;font-weight:600;letter-spacing:-.02em;font-family:Inter,system-ui,sans-serif">{name}</span>{badge("Online", "green")}{chip(kind)}</div>'
            f'<span style="color:{FAINT};font-size:12.5px">{meta}</span></div><span style="margin-left:auto;display:flex;gap:8px">{right}</span></div>')


DEV_TABS = ['Overview', 'Telemetry', 'Config', 'Commands', 'Connect']


def rail_btn(icon, text, sub='', danger=False):
    c = RED if danger else SOFT
    s = f'<span style="color:{FAINT};font-size:12px;margin-left:auto">{sub}</span>' if sub else ''
    return (f'<div style="height:36px;display:flex;align-items:center;gap:10px;padding:0 10px;margin:0 -10px;border-radius:8px;color:{c}">'
            f'{ic(P[icon], 14, RED if danger else MUTED)}{text}{s}</div>')


def code_line(cmd):
    return (f'<div style="height:34px;display:flex;align-items:center;gap:8px;padding:0 6px 0 12px;border-radius:8px;background:rgba(255,255,255,.035);border:1px solid rgba(255,255,255,.06)">'
            f'<span class="mono" style="color:{FAINT}">$</span><span class="mono" style="color:{TEXT}">{cmd}</span>'
            f'<span style="margin-left:auto;width:26px;height:26px;border-radius:6px;display:flex;align-items:center;justify-content:center">{ic(P["copy"], 13, MUTED)}</span></div>')


def wrap(header, sub_left, sub_right, main, rail_html, rail_w=300):
    return f'''<div style="flex:1;min-height:0;padding:20px 24px 20px 28px;display:flex;flex-direction:column;gap:16px">
      {header}
      {utabs(DEV_TABS, 'Connect')}
      <div style="display:flex;align-items:center;gap:12px">{sub_left}<span style="margin-left:auto;display:flex;align-items:center;gap:10px;color:{MUTED};font-size:12.5px">{sub_right}</span></div>
      <div style="flex:1;min-height:0;display:grid;grid-template-columns:minmax(0,1fr) {rail_w}px;gap:14px">
        <div style="min-height:0;display:flex;flex-direction:column;gap:12px">{main}</div>
        <div style="min-height:0;display:flex;flex-direction:column;gap:12px">{rail_html}</div>
      </div>
    </div>'''


GW_HEAD = dev_header('SL-GW-0141', 'Raspberry Pi 4 · Debian 12', 'Gateway for 12 poles on Canal Road · agent 1.8.2 · last seen now')
GW_SEG = lambda cur: seg(['Terminal', 'Ports', 'Files'], cur)  # noqa: E731
LIVE = (f'<span style="display:flex;align-items:center;gap:6px"><span style="width:7px;height:7px;border-radius:99px;background:{GREEN};box-shadow:0 0 0 3px rgba(76,195,138,.15)"></span>'
        f'<span style="color:{TEXT}">Connected</span></span>')



def _fix_head():
    pass


GW_HEAD = dev_header('SL-GW-0141', 'Raspberry Pi 4 · Debian 12', 'Gateway for 12 poles on Canal Road · floor-agent 0.3.1 · last seen now',
                     right=btn('Snapshot', icon='gauge') + btn('Open in terminal', icon='copy'))
PC_HEAD = dev_header('SL-PC-0215', 'ESP32-S3 · firmware 2.4.1', 'Pole controller, Canal Road pole 15 · Floor C SDK 1.2 · on the mesh through SL-GW-0141',
                     icon='cpu', color='#e9b45a', right=btn('Snapshot', icon='gauge'))


def cap_strip(items, cur):
    """The capabilities this device advertised. Each one is a tab; an off one says why."""
    out = ''
    for name, icon, on, note in items:
        if on:
            sel = name == cur
            st = (f'background:rgba(255,255,255,.08);border:1px solid rgba(255,255,255,.12);color:{INK};font-weight:500;box-shadow:0 1px 2px rgba(0,0,0,.25)'
                  if sel else f'border:1px solid rgba(255,255,255,.07);color:{SOFT}')
            n = f'<span class="n" style="color:{FAINT};font-weight:400;font-size:12px">{note}</span>' if note else ''
            out += f'<span style="height:32px;display:flex;align-items:center;gap:7px;padding:0 12px;border-radius:9px;white-space:nowrap;{st}">{ic(P[icon], 14, GREEN if sel else MUTED)}{name}{n}</span>'
        else:
            out += (f'<span style="height:32px;display:flex;align-items:center;gap:7px;padding:0 12px;border-radius:9px;white-space:nowrap;border:1px dashed rgba(255,255,255,.08);color:{FAINT}">'
                    f'{ic(P[icon], 14, "#3a3d43")}{name}<span style="font-size:12px;color:{FAINT}">· {note}</span></span>')
    return f'<div style="display:flex;align-items:center;gap:6px;flex-wrap:nowrap">{out}</div>'


GW_CAPS = [('Shell', 'term', True, ''), ('Logs', 'docs', True, ''), ('Files', 'folder', True, '3 roots'), ('Forward', 'plug', True, '3 open'),
           ('Serial', 'cpu', True, 'ttyUSB0'), ('ssh', 'key', False, 'off in the project policy')]
PC_CAPS = [('Console', 'term', True, ''), ('Logs', 'docs', True, ''), ('Variables', 'gauge', True, '6'), ('Files', 'folder', True, '2 blobs'),
           ('Crashes', 'ban', True, '1 new'), ('Forward', 'plug', False, 'Linux devices only')]


def sel(lbl, v, w=None, mono=False):
    ww = f'width:{w}px;' if w else ''
    return (f'<span style="height:30px;{ww}display:inline-flex;align-items:center;gap:8px;padding:0 10px;border-radius:8px;border:1px solid rgba(255,255,255,.09);background:rgba(255,255,255,.025);white-space:nowrap">'
            f'<span style="color:{FAINT};font-size:12px">{lbl}</span><span class="{"mono" if mono else ""}" style="color:{TEXT}">{v}</span>'
            f'<span style="margin-left:auto;display:flex">{ic(P["updown"], 12, FAINT, 2)}</span></span>')


def rec_pill():
    return (f'<span style="height:24px;display:inline-flex;align-items:center;gap:6px;padding:0 9px;border-radius:99px;background:rgba(229,72,77,.13);color:{RED};font-size:12px;font-weight:500">'
            f'<span style="width:7px;height:7px;border-radius:99px;background:{RED};box-shadow:0 0 0 3px rgba(229,72,77,.18)"></span>Recording</span>')


def dev_page(header, caps, cur, bar, content):
    return f'''<div style="flex:1;min-height:0;padding:20px 24px 20px 28px;display:flex;flex-direction:column;gap:14px">
      {header}
      {utabs(DEV_TABS, 'Connect')}
      {cap_strip(caps, cur)}
      {bar}
      <div style="flex:1;min-height:0;display:flex;gap:12px">{content}</div>
    </div>'''


def bar(left, right):
    return f'<div style="display:flex;align-items:center;gap:8px">{left}<span style="margin-left:auto;display:flex;align-items:center;gap:10px;color:{MUTED};font-size:12.5px">{right}</span></div>'


def log_lines(rows):
    lv = {'I': (T_BLU, 'INFO'), 'W': (T_AMB, 'WARN'), 'E': (T_RED, 'ERR '), 'D': (T_DIM, 'DBG ')}
    out = []
    for ts, l, tag, msg in rows:
        if l is None:
            out.append(f'{t(T_DIM, ts)}  {t(T_GRN, "&gt;", True)} {t(T_FG, msg, True)}')
        else:
            c, w = lv[l]
            out.append(f'{t(T_DIM, ts)}  {t(c, w)} {t(T_VIO, tag.ljust(7))}{t(T_FG if l != "D" else T_DIM, msg)}')
    return out


def dark_head(title, right):
    return (f'<div style="height:38px;flex-shrink:0;display:flex;align-items:center;gap:10px;padding:0 14px;background:{T_BAR};border-bottom:1px solid {T_LINE};font-size:12px;color:{T_DIM}">'
            f'<span style="color:{T_FG};font-weight:500">{title}</span><span style="margin-left:auto;display:flex;align-items:center;gap:12px">{right}</span></div>')


def dark_pane(title, right, lines, w=None, extra_foot=''):
    ww = f'width:{w}px;flex-shrink:0;' if w else 'flex:1;'
    return (f'<div style="{ww}min-width:0;display:flex;flex-direction:column;border-radius:12px;overflow:hidden;background:{T_BG};border:1px solid {T_LINE};box-shadow:0 1px 2px rgba(0,0,0,.25)">'
            f'{dark_head(title, right)}<div class="mono" style="flex:1;min-height:0;overflow:hidden;padding:12px 14px;font-size:12px;line-height:1.75;color:{T_FG};white-space:pre">{"<br>".join(lines)}</div>{extra_foot}</div>')


def dchip(text, on=False):
    return (f'<span style="height:22px;display:inline-flex;align-items:center;padding:0 8px;border-radius:6px;font-size:11.5px;'
            f'{"background:#22252a;color:" + T_FG if on else "color:" + T_DIM}">{text}</span>')


# --- 8A · Linux device: terminal left, live logs right -----------------------------------------------------

def gw_terminal():
    lines = [
        t(T_DIM, 'SL-GW-0141 answered in 0.8 s and dialled back to Floor. No port is open on the device.'),
        '',
        prompt('floor-agent status'),
        f'{t(T_DIM, "agent    ")}{t(T_FG, "0.3.1")}   {t(T_DIM, "up 6d 4h")}',
        f'{t(T_DIM, "link     ")}{t(T_GRN, "connected")}  floor.yarrel.io:443  {t(T_DIM, "rtt 61 ms")}',
        f'{t(T_DIM, "mesh     ")}12 poles, {t(T_AMB, "1 not seen for 2 h (SL-PC-0217)")}',
        '',
        prompt('sudo systemctl restart lightd'),
        prompt('lightctl ping SL-PC-0217'),
        f'PING SL-PC-0217 via SL-PC-0216 ... {t(T_RED, "no reply")}',
        prompt('lightctl mesh route SL-PC-0217'),
        f'{t(T_DIM, "hop 1")}  SL-PC-0216   rssi -74',
        f'{t(T_DIM, "hop 2")}  SL-PC-0217   {t(T_RED, "no ack (3 tries)")}',
        prompt('lightctl mesh reroute SL-PC-0217 --via SL-PC-0218'),
        f'route set, {t(T_GRN, "reply in 184 ms")}',
        prompt(''),
    ]
    tright = (f'<span style="display:flex;align-items:center;gap:6px"><span style="width:6px;height:6px;border-radius:99px;background:{T_GRN}"></span>61 ms</span>'
              f'<span>120 × 32</span>{ic(P["search"], 13, T_DIM, 2)}{ic(P["expand"], 13, T_DIM, 2)}')
    term = terminal(lines, [('host · floor', True), ('lightd · root', False)], tright)
    logs = log_lines([('17:02:09', 'W', 'mesh', 'SL-PC-0217 parent lost'), ('17:02:11', 'W', 'mesh', 'timeout (3/3), stale'),
                      ('17:02:11', 'I', 'mesh', 'reroute via SL-PC-0216'), ('17:03:40', 'E', 'mesh', 'no route after 3 hops'),
                      ('17:04:02', 'I', 'report', '11 of 12 poles ok'), ('17:05:13', 'I', 'lightd', 'stopping (signal TERM)'),
                      ('17:05:14', 'I', 'lightd', 'started, version 2.4.0'), ('17:05:16', 'I', 'sched', '22:00 to 40%, 05:30 off'),
                      ('17:05:31', 'W', 'mesh', 'SL-PC-0217 no ack'), ('17:05:58', 'I', 'mesh', 'route set via 0218'),
                      ('17:06:00', 'I', 'mesh', 'SL-PC-0217 back, 184 ms'), ('17:06:02', 'I', 'report', '12 of 12 poles ok')])
    lfoot = (f'<div style="height:40px;flex-shrink:0;display:flex;align-items:center;gap:4px;padding:0 10px;border-top:1px solid {T_LINE};background:{T_BAR}">'
             f'{dchip("All", True)}{dchip("Info")}{dchip("Warn")}{dchip("Error")}<span style="margin-left:auto;display:flex;align-items:center;gap:6px;color:{T_DIM};font-size:12px">{ic(P["search"], 12, T_DIM, 2)}Last 7 days</span></div>')
    lpane = dark_pane('Live logs', f'<span>unit lightd</span>{ic(P["pause"], 12, T_DIM, 2)}{ic(P["download"], 12, T_DIM, 2)}', logs, 420, lfoot)
    left = sel('Run on', 'Host') + sel('As', 'floor', mono=True) + (f'<span style="height:30px;width:260px;display:inline-flex;align-items:center;gap:8px;padding:0 10px;border-radius:8px;border:1px solid rgba(255,255,255,.09);background:rgba(255,255,255,.025)">'
                                                                     f'<span style="color:{FAINT};font-size:12px">Reason</span><span style="color:{TEXT}">Pole 0217 stale</span></span>')
    right = (f'{rec_pill()}<span style="display:flex;align-items:center;gap:6px;color:#e9b45a">{ic(P["clock"], 13, "#e9b45a")}Idle, closes in 1:42</span>'
             f'<span style="color:#3a3d43">·</span><span class="n">12 of 120 min</span>{btn("End session", danger=True)}')
    return board('8A · Connect on a Linux device: shell left, live logs right', side('Devices'),
                 pane(['Devices', 'SL-GW-0141'], dev_page(GW_HEAD, GW_CAPS, 'Shell', bar(left, right), term + lpane), project=SL, lbl='Device'))


# --- 8B · Passkey step before a shell opens ----------------------------------------------------------------------

def passkey():
    ghost_lines = [t('#2a2d32', l) for l in ['floor@sl-gw-0141:~$ floor-agent status', 'agent    0.3.1   up 6d 4h', 'link     connected  floor.yarrel.io:443',
                                              '', 'floor@sl-gw-0141:~$ journalctl -u lightd -n 5', '17:02:11 lightd[812]: pole SL-PC-0217 timeout']]
    card_html = f'''<div style="position:absolute;left:50%;top:50%;transform:translate(-50%,-50%);width:420px;border-radius:14px;background:#17181a;border:1px solid rgba(255,255,255,.1);box-shadow:0 30px 70px -20px rgba(0,0,0,.85);overflow:hidden">
        <div style="padding:24px 24px 18px;display:flex;flex-direction:column;align-items:center;text-align:center;gap:10px">
          {halo('key', GREEN, 46)}
          <span style="color:{INK};font-size:16px;font-weight:600;letter-spacing:-.015em;margin-top:6px">Confirm it’s you to open a shell</span>
          <span style="color:{MUTED};line-height:1.5">Shells, serial, files and forwards need a sign-in from the last 15 minutes. Yours was 3 hours ago.</span>
        </div>
        <div style="padding:0 24px 18px;display:flex;flex-direction:column;gap:12px">
          <div style="display:flex;flex-direction:column;gap:6px"><span style="color:{MUTED};font-size:12px">Reason <span style="color:{FAINT}">· this project asks for one</span></span>
            <div style="height:36px;display:flex;align-items:center;padding:0 12px;border-radius:8px;border:1px solid rgba(76,195,138,.45);background:rgba(255,255,255,.03);color:{TEXT};box-shadow:0 0 0 3px rgba(76,195,138,.12)">Pole 0217 stale<span style="width:1.5px;height:15px;background:{INK};margin-left:1px"></span></div></div>
          <div style="display:grid;grid-template-columns:1fr 1fr;gap:10px">{sel("Run on", "Host")}{sel("As", "floor", mono=True)}</div>
        </div>
        <div style="padding:14px 24px;border-top:1px solid {LINE};background:rgba(255,255,255,.015);display:flex;align-items:center;gap:10px">
          <span style="color:{FAINT};font-size:12px;display:flex;align-items:center;gap:6px">{ic(P["eye"], 13, FAINT)}Recorded, up to 2 h</span>
          <span style="margin-left:auto;display:flex;gap:8px">{btn("Cancel")}{btn("Use passkey", True, "key")}</span>
        </div>
      </div>'''
    term = (f'<div style="flex:1;min-width:0;position:relative;border-radius:12px;overflow:hidden;background:{T_BG};border:1px solid {T_LINE}">'
            f'<div class="mono" style="padding:16px;font-size:12.5px;line-height:1.75;white-space:pre">{"<br>".join(ghost_lines)}</div>{card_html}</div>')
    right = f'<span style="color:{MUTED}">Nothing is opened until you confirm</span>'
    left = f'<span style="display:flex;align-items:center;gap:8px;color:{MUTED}">{ic(P["term"], 14, FAINT)}New shell on <span class="mono" style="color:{TEXT}">SL-GW-0141</span></span>'
    return board('8B · Before a shell: confirm with a passkey, give a reason', side('Devices'),
                 pane(['Devices', 'SL-GW-0141'], dev_page(GW_HEAD, GW_CAPS, 'Shell', bar(left, right), term), project=SL, lbl='Device'))


# --- 8C · Microcontroller: REPL, variables, log level ----------------------------------------------------------------

def spark(vals, w=120, h=26, color=GREEN):
    mx, mn = max(vals), min(vals)
    pts = ' '.join(f'{i * w / (len(vals) - 1):.1f},{h - 2 - (v - mn) / ((mx - mn) or 1) * (h - 4):.1f}' for i, v in enumerate(vals))
    return f'<svg width="{w}" height="{h}" viewBox="0 0 {w} {h}" style="display:block"><polyline points="{pts}" fill="none" stroke="{color}" stroke-width="1.5" stroke-linejoin="round"/></svg>'


def mcu_console():
    rows = [('17:01:58.204', 'I', 'mesh', 'parent SL-PC-0216, rssi -71 dBm'), ('17:02:03.881', 'D', 'relay', 'zero-cross ok, 50.02 Hz'),
            ('17:02:09.410', 'W', 'mesh', 'parent lost, scanning 3 channels'), ('17:02:11.006', 'E', 'mesh', 'no route after 3 hops'),
            ('17:02:11.007', 'I', 'app', 'holding last schedule: 40% until 05:30'), ('17:03:44.512', 'I', 'mesh', 'joined via SL-PC-0214, rssi -78 dBm'),
            ('17:03:44.890', 'I', 'floor', 'link up, 14 queued readings sent'), ('17:04:31.002', None, '', 'diag.heap'),
            ('17:04:31.044', 'I', 'diag', 'heap free 141,312  largest block 64,512'), ('17:04:52.300', None, '', 'relay.set 3 on'),
            ('17:04:52.341', 'I', 'relay', 'switch 3 on, by console (Sara Khan)')]
    sugg = ''.join(
        f'<div style="height:30px;display:flex;align-items:center;gap:12px;padding:0 10px;border-radius:6px;{"background:#1c1e22" if i == 0 else ""}">'
        f'<span class="mono" style="color:{T_FG}">{c}</span><span class="mono" style="color:{T_DIM}">{a}</span><span style="margin-left:auto;color:{T_DIM};font-size:12px">{d}</span></div>'
        for i, (c, a, d) in enumerate([('dim', '&lt;level 0-100&gt;', 'Set brightness now'), ('dim.schedule', '', 'Print the schedule'), ('diag.mesh', '', 'Parent, hops and RSSI')]))
    foot_html = f'''<div style="position:relative;flex-shrink:0;border-top:1px solid {T_LINE};background:{T_BAR}">
        <div style="position:absolute;left:12px;bottom:52px;width:420px;border-radius:10px;background:#16171a;border:1px solid {T_LINE};box-shadow:0 20px 40px -12px rgba(0,0,0,.7);padding:5px">
          <div style="height:26px;display:flex;align-items:center;padding:0 10px;color:{T_DIM};font-size:11.5px">From the device’s manifest · firmware 2.4.1</div>{sugg}</div>
        <div class="mono" style="height:46px;display:flex;align-items:center;gap:8px;padding:0 14px;font-size:12.5px;color:{T_FG}">{t(T_GRN, "&gt;", True)}<span>dim</span><span style="display:inline-block;width:8px;height:15px;background:{T_FG}"></span>
          <span style="margin-left:auto;font-family:Inter,system-ui,sans-serif;font-size:12px;color:{T_DIM};display:flex;gap:14px"><span>Tab to complete</span><span>↑ history</span></span></div>
      </div>'''
    term = terminal(log_lines(rows), [('Console', True)], f'<span>Tags: all</span>{ic(P["pause"], 13, T_DIM, 2)}{ic(P["search"], 13, T_DIM, 2)}', cursor=False, foot_html=foot_html)
    vars_ = [('heap_free', '141 KB', [150, 148, 149, 146, 147, 144, 145, 142, 143, 141], GREEN), ('rssi', '-78 dBm', [-71, -72, -71, -90, -95, -80, -79, -78, -78, -78], '#e9b45a'),
             ('relay_temp', '41.2 °C', [39, 39.5, 40, 40.2, 40.8, 41, 41.1, 41.2, 41.2, 41.2], GREEN)]
    vh = ''.join(f'<div style="display:flex;align-items:center;gap:12px;height:40px;{"border-top:1px solid rgba(255,255,255,.04)" if i else ""}">'
                 f'<span class="mono" style="color:{TEXT};width:96px">{n}</span>{spark(v, 92, 24, c)}<span class="n" style="margin-left:auto;color:{INK};font-weight:500">{val}</span></div>'
                 for i, (n, val, v, c) in enumerate(vars_))
    varp = panel('Variables', vh, right=f'<span style="display:flex;align-items:center;gap:6px;color:{FAINT};font-size:12px"><span style="width:6px;height:6px;border-radius:99px;background:{GREEN}"></span>Watching, every 1 s</span>', pad='2px 20px 6px')
    lvl = panel('Log level', f'''<div style="display:flex;flex-direction:column;gap:10px">{seg(['Error', 'Warn', 'Info', 'Debug'], 'Debug')}
        <div style="display:flex;align-items:center;gap:8px;color:{MUTED};font-size:12px;line-height:1.45">{ic(P["clock"], 13, "#e9b45a")}<span>Back to <span style="color:{TEXT}">Warn</span> at 17:34, in 28 min</span></div></div>''',
                right=btn('Extend', icon='clock'), pad='10px 20px 14px')
    inp = lambda v: f'<div class="mono" style="height:28px;flex:1;box-sizing:border-box;display:flex;align-items:center;padding:0 10px;border-radius:7px;border:1px solid rgba(255,255,255,.09);background:rgba(255,255,255,.025);color:{TEXT}">{v}</div>'  # noqa: E731
    slider = (f'<div style="flex:1;height:28px;display:flex;align-items:center;gap:10px"><div style="flex:1;height:4px;border-radius:99px;background:rgba(255,255,255,.08);position:relative">'
              f'<div style="width:40%;height:100%;border-radius:99px;background:{GREEN}"></div><span style="position:absolute;left:calc(40% - 7px);top:-5px;width:14px;height:14px;border-radius:99px;background:#ffffff;box-shadow:0 1px 3px rgba(0,0,0,.4)"></span></div>'
              f'<span class="mono" style="color:{TEXT}">40</span></div>')
    forms = [('relay.set', f'<span style="color:{FAINT};font-size:12px">switch</span><div style="width:54px;display:flex">{inp("3")}</div><span style="color:{FAINT};font-size:12px">on</span>{toggle(True)}<span style="flex:1"></span>'),
             ('dim', f'<span style="color:{FAINT};font-size:12px">level</span>{slider}')]
    fh = ''.join(f'<div style="display:flex;flex-direction:column;gap:8px;padding:11px 0;{"border-top:1px solid rgba(255,255,255,.04)" if i else ""}">'
                 f'<span class="mono" style="color:{INK};font-size:12.5px;font-weight:500">{n}</span><div style="display:flex;align-items:center;gap:10px">{f}<span style="flex-shrink:0">{btn("Run", icon="play")}</span></div></div>' for i, (n, f) in enumerate(forms))
    cmdp = panel('Commands', fh, right=f'<span style="color:{FAINT};font-size:12px">2 of 9 · all</span>', pad='0 20px 4px')
    left = f'<span style="display:flex;align-items:center;gap:8px;color:{MUTED}">{ic(P["route"], 14, FAINT)}Over its MQTT link, through <span class="mono" style="color:{TEXT}">SL-GW-0141</span></span>'
    right = f'{LIVE}<span style="color:#3a3d43">·</span><span>Commands run the same handlers as your API</span>'
    rail = f'<div style="width:350px;flex-shrink:0;display:flex;flex-direction:column;gap:12px">{varp}{cmdp}{lvl}</div>'
    return board('8C · Connect on a microcontroller: console, commands as forms, variables, log level', side('Devices'),
                 pane(['Devices', 'SL-PC-0215'], dev_page(PC_HEAD, PC_CAPS, 'Console', bar(left, right), term + rail), project=SL, lbl='Device'))


# --- 8D · Microcontroller: commands as forms, crashes with a decoded backtrace -----------------------------------------

def mcu_crashes():
    crashes = [('Today 17:02', 'Task watchdog', 'mesh', '2.4.1', 'Decoded', True), ('Dec 8 03:14', 'Brownout', '', '2.4.1', 'No dump', False),
               ('Nov 30 22:40', 'LoadProhibited', 'relay', '2.3.9', 'Decoded', False), ('Nov 21 06:02', 'Task watchdog', 'mesh', '2.3.9', 'No symbols', False)]
    cols = 'grid-template-columns:110px minmax(0,1fr) 64px 92px'
    crh = f'<div style="display:grid;{cols};gap:12px;align-items:center;height:34px;border-bottom:1px solid {LINE};color:{FAINT};font-size:12px"><span>When</span><span>Reset reason</span><span>Firmware</span><span></span></div>'
    for when, why, task, fw, st, cur in crashes:
        tag = badge('New', 'amber', False) if cur else (chip(st))
        crh += (f'<div style="display:grid;{cols};gap:12px;align-items:center;height:50px;margin:0 -10px;padding:0 10px;border-radius:8px;border-bottom:1px solid rgba(255,255,255,.04);{"background:rgba(255,255,255,.05)" if cur else ""}">'
                f'<span class="n" style="color:{MUTED}">{when}</span><div style="display:flex;flex-direction:column;gap:2px;min-width:0"><span style="color:{INK if cur else TEXT}">{why}</span>'
                f'<span style="color:{FAINT};font-size:12px">{"task " + task if task else "power lost, nothing saved"}</span></div>'
                f'<span class="mono" style="color:{SOFT}">{fw}</span><span style="display:flex;justify-content:flex-end">{tag}</span></div>')
    crp = panel('Crashes', crh, desc='Core dumps upload over HTTPS after the reboot.', right=f'<span style="color:{FAINT};font-size:12px">Last 30 days</span>', pad='6px 20px 8px')
    snap = panel('At the crash', kv([('Heap free', '38 KB, low 12 KB'), ('Signal', '-93 dBm, no parent'), ('Uptime', '3 d 1 h'), ('Task mesh stack', '96 bytes left')]), pad='4px 20px 6px')
    syms = panel('Symbols', kv([('2.4.1', 'app.elf, uploaded with the release'), ('2.3.9', 'app.elf'), ('2.3.8 and older', 'None, raw addresses only')]),
                 right=f'<span class="mono" style="color:{FAINT};font-size:11.5px">floor releases create --symbols</span>', pad='4px 20px 6px')
    bt = [f'{t(T_RED, "Task watchdog got triggered.")}', f'{t(T_DIM, "Tasks that failed to reset in time: mesh (CPU 0)")}', '',
          f'{t(T_DIM, "Core 0 register dump")}', f'{t(T_DIM, "PC  0x400d3f2a   PS  0x00060530   A0  0x800d41b6")}', '',
          f'{t(T_DIM, "#0")} {t(T_FG, "mesh_route_find")}      {t(T_DIM, "components/mesh/route.c:")}{t(T_AMB, "212")}',
          f'   {t(T_DIM, "while (hop->next) {   // hop list looped after reroute")}',
          f'{t(T_DIM, "#1")} {t(T_FG, "mesh_rejoin")}          {t(T_DIM, "components/mesh/join.c:")}{t(T_AMB, "88")}',
          f'{t(T_DIM, "#2")} {t(T_FG, "mesh_task")}            {t(T_DIM, "components/mesh/task.c:")}{t(T_AMB, "41")}',
          f'{t(T_DIM, "#3")} {t(T_FG, "vPortTaskWrapper")}     {t(T_DIM, "freertos/port.c:")}{t(T_AMB, "162")}', '',
          f'{t(T_DIM, "Decoded with app.elf from release 2.4.1 · sha 5e0c…a91f")}']
    btp = dark_pane('Backtrace · Task watchdog · Today 17:02', f'<span>4 frames</span>{ic(P["download"], 12, T_DIM, 2)}{ic(P["copy"], 12, T_DIM, 2)}', bt, None)
    left = f'<span style="display:flex;align-items:center;gap:8px;color:{MUTED}">{ic(P["ban"], 14, FAINT)}Time, reset reason, firmware, and the backtrace decoded with the release’s symbols</span>'
    right = btn('Download dump', icon='download') + btn('Open an issue', icon='code')
    content = (f'<div style="width:470px;flex-shrink:0;display:flex;flex-direction:column;gap:12px">{crp}{syms}</div>'
               f'<div style="flex:1;min-width:0;display:flex;flex-direction:column;gap:12px"><div style="flex:1;min-height:0;display:flex">{btp}</div>{snap}</div>')
    return board('8D · Microcontroller: crashes with a decoded backtrace', side('Devices'),
                 pane(['Devices', 'SL-PC-0215'], dev_page(PC_HEAD, PC_CAPS, 'Crashes', bar(left, right), content), project=SL, lbl='Device'))


# --- 8E · Logs: live tail, filters, search the last 7 days ------------------------------------------------------------

def logs_page():
    hist = [3, 4, 2, 5, 3, 2, 4, 6, 3, 2, 3, 4, 2, 3, 18, 26, 9, 4, 3, 2, 3, 4, 3, 2, 3, 5, 4, 3, 2, 3, 4, 31, 12, 3]
    mx = max(hist)
    bars = ''.join(f'<span style="flex:1;align-self:flex-end;height:{max(3, v / mx * 52):.0f}px;border-radius:2px;background:{"#e9b45a" if v > 15 else "rgba(255,255,255,.14)"}"></span>' for v in hist)
    histo = (f'<div style="border:1px solid {LINE};border-radius:12px;background:rgba(255,255,255,.018);padding:12px 16px 10px;display:flex;flex-direction:column;gap:8px">'
             f'<div style="display:flex;align-items:center;gap:10px"><span style="color:{INK};font-weight:500">118 lines match</span><span style="color:{FAINT};font-size:12px">in the last 7 days</span>'
             f'<span style="margin-left:auto;display:flex;gap:14px;color:{FAINT};font-size:12px"><span>Dec 4</span><span>Dec 7</span><span>Today</span></span></div>'
             f'<div style="height:54px;display:flex;gap:3px">{bars}</div></div>')
    rows = [('Dec 11 17:06:00', 'I', 'mesh', 'SL-PC-0217 back, 184 ms'), ('Dec 11 17:05:31', 'W', 'mesh', 'SL-PC-0217 no ack'),
            ('Dec 11 17:03:40', 'E', 'mesh', 'SL-PC-0217: no route after 3 hops'), ('Dec 11 17:02:11', 'W', 'mesh', 'SL-PC-0217 timeout (3/3), marking stale'),
            ('Dec 11 17:02:09', 'W', 'mesh', 'SL-PC-0217 parent lost'), ('Dec 9 02:41:17', 'W', 'mesh', 'SL-PC-0217 timeout (1/3)'),
            ('Dec 9 02:40:55', 'W', 'mesh', 'SL-PC-0217 rssi -93 dBm, below -90'), ('Dec 8 03:14:02', 'E', 'power', 'SL-PC-0217 brownout reset reported'),
            ('Dec 8 03:13:58', 'W', 'power', 'feeder 4 voltage 182 V'), ('Dec 6 21:10:44', 'I', 'ota', 'SL-PC-0217 on firmware 2.4.1'),
            ('Dec 6 21:08:12', 'I', 'ota', 'SL-PC-0217 downloading 2.4.1, ring 2')]
    lines = []
    for ts, l, tag, msg in rows:
        c, w = {'I': (T_BLU, 'INFO'), 'W': (T_AMB, 'WARN'), 'E': (T_RED, 'ERR ')}[l]
        lines.append(f'{t(T_DIM, ts)}  {t(c, w)} {t(T_VIO, tag.ljust(7))}{t(T_FG, msg.replace("SL-PC-0217", "<span style=background:#3a3115;color:#f1d08a;border-radius:3px>SL-PC-0217</span>"))}')
    lpane = dark_pane('lightd, SL-GW-0141', f'<span>11 of 118</span>{ic(P["download"], 12, T_DIM, 2)}', lines)
    search = (f'<span style="height:30px;width:320px;display:inline-flex;align-items:center;gap:8px;padding:0 10px;border-radius:8px;border:1px solid rgba(76,195,138,.45);background:rgba(255,255,255,.03);box-shadow:0 0 0 3px rgba(76,195,138,.1)">'
              f'{ic(P["search"], 13, MUTED, 2)}<span class="mono" style="color:{TEXT}">SL-PC-0217</span><span class="k" style="margin-left:auto">esc</span></span>')
    left = search + sel('Unit', 'lightd', mono=True) + seg(['All', 'Info', 'Warn', 'Error'], 'All') + sel('Range', '7 days')
    right = btn('Live tail', icon='play') + btn('Download', icon='download')
    content = f'<div style="flex:1;min-width:0;display:flex;flex-direction:column;gap:12px">{histo}{lpane}</div>'
    return board('8E · Logs: live tail, filters, search the last 7 days', side('Devices'),
                 pane(['Devices', 'SL-GW-0141'], dev_page(GW_HEAD, GW_CAPS, 'Logs', bar(left, right), content), project=SL, lbl='Device'))


# --- 8F · Files, limited to the policy's roots ------------------------------------------------------------------------

def files():
    roots = [('/etc/floor', 'read, write', False), ('/opt/lightd', 'read, write', False), ('/var/log', 'read only', True)]
    rh = ''.join(f'<div style="display:flex;align-items:center;gap:9px;height:44px;padding:0 10px;border-radius:8px;{"background:rgba(255,255,255,.06)" if o else ""}">'
                 f'{ic(P["folder"], 14, GREEN if o else FAINT)}<div style="display:flex;flex-direction:column;gap:1px"><span class="mono" style="color:{INK if o else TEXT};font-size:12.5px">{n}</span><span style="color:{FAINT};font-size:11.5px">{m}</span></div></div>' for n, m, o in roots)
    rootcol = (f'<div style="width:210px;flex-shrink:0;padding:12px 8px;border-right:1px solid {LINE};display:flex;flex-direction:column;gap:2px">'
               f'<span style="height:24px;display:flex;align-items:center;padding:0 10px;color:{FAINT};font-size:12px">Roots in the device policy</span>{rh}'
               f'<span style="margin-top:auto;padding:10px;color:{FAINT};font-size:12px;line-height:1.5">Anything outside these isn’t listed. Change them in <span class="mono">/etc/floor/connect.toml</span> with a release.</span></div>')
    flist = [('lightd/', '', '17:04', False, True), ('lightd.log', '2.1 MB', '17:04', True, False), ('lightd.log.1', '8.0 MB', 'Dec 10', False, False),
             ('mesh-trace.bin', '412 KB', '17:02', False, False), ('syslog', '1.4 MB', '17:06', False, False), ('floor-agent.log', '96 KB', '17:05', False, False)]
    cols = 'grid-template-columns:minmax(0,1fr) 90px 80px 60px'
    rows = f'<div style="display:grid;{cols};gap:12px;align-items:center;height:34px;border-bottom:1px solid {LINE};color:{FAINT};font-size:12px"><span>Name</span><span>Size</span><span>Changed</span><span></span></div>'
    for n, s, m, cur, d in flist:
        rows += (f'<div style="display:grid;{cols};gap:12px;align-items:center;height:42px;border-bottom:1px solid rgba(255,255,255,.04);margin:0 -10px;padding:0 10px;border-radius:7px;{"background:rgba(76,195,138,.07)" if cur else ""}">'
                 f'<span style="display:flex;align-items:center;gap:10px;color:{INK if cur else TEXT}">{ic(P["folder" if d else "file"], 14, GREEN if cur else FAINT)}<span class="mono" style="font-size:12.5px">{n}</span></span>'
                 f'<span class="n" style="color:{SOFT}">{s}</span><span class="n" style="color:{MUTED}">{m}</span><span style="display:flex;justify-content:flex-end">{"" if d else ic(P["download"], 14, MUTED)}</span></div>')
    drop = (f'<div style="margin-top:14px;height:74px;border-radius:10px;border:1.5px dashed rgba(76,195,138,.4);background:rgba(76,195,138,.05);display:flex;align-items:center;justify-content:center;gap:10px;color:{SOFT}">'
            f'{ic(P["upload"], 16, GREEN)}<span>Drop <span class="mono" style="color:{INK}">lightd-2.4.1.conf</span> to upload to <span class="mono">/etc/floor</span></span></div>')
    listcol = (f'<div style="flex:1;min-width:0;padding:6px 20px 16px;display:flex;flex-direction:column">'
               f'<div style="height:44px;display:flex;align-items:center;gap:4px"><span class="mono" style="color:{MUTED}">/var/log</span><span style="margin-left:6px">{chip("read only")}</span>'
               f'<span style="margin-left:auto;display:flex;gap:8px">{btn("Upload", icon="upload")}</span></div>{rows}{drop}</div>')
    browser = (f'<div style="flex:1;min-width:0;border:1px solid {LINE};border-radius:12px;background:rgba(255,255,255,.018);box-shadow:0 1px 2px rgba(0,0,0,.25);display:flex;overflow:hidden">{rootcol}{listcol}</div>')
    tr = [('lightd.log', 'Downloading', 64, '1.3 of 2.1 MB', ''), ('lightd-2.4.0.conf', 'Uploaded to /etc/floor', 100, '4 KB · 16:51', '9f2c 41aa 07de … 3b10'),
          ('mesh-trace.bin', 'Downloaded', 100, '412 KB · 16:49', 'c07e 1d54 aa02 … e8f1')]
    trh = ''.join(f'<div style="display:flex;flex-direction:column;gap:7px;padding:12px 0;{"border-top:1px solid rgba(255,255,255,.04)" if i else ""}">'
                  f'<div style="display:flex;align-items:center;gap:8px">{ic(P["download" if "Down" in s else "upload"], 13, GREEN if p < 100 else FAINT)}<span class="mono" style="color:{TEXT};font-size:12.5px">{n}</span><span class="n" style="margin-left:auto;color:{FAINT};font-size:12px">{d}</span></div>'
                  + (f'<div style="height:4px;border-radius:99px;background:rgba(255,255,255,.06)"><div style="width:{p}%;height:100%;border-radius:99px;background:{GREEN}"></div></div><span style="color:{MUTED};font-size:12px">{s}</span>' if p < 100 else
                     f'<span style="color:{MUTED};font-size:12px">{s}</span><span style="display:flex;align-items:center;gap:6px">{ic(P["check"], 12, GREEN, 2.2)}<span class="mono" style="color:{FAINT}">SHA-256 {sha}</span></span>')
                  + '</div>' for i, (n, s, p, d, sha) in enumerate(tr))
    trans = panel('Transfers', trh, right=f'<span style="color:{FAINT};font-size:12px">This session</span>', pad='2px 20px 8px')
    rules = panel('', kv([('Biggest file', '100 MB'), ('In the audit log', 'Path, size and SHA-256'), ('Kept by Floor', 'Nothing, it streams through')]), pad='4px 20px 6px')
    left = f'<span style="display:flex;align-items:center;gap:8px;color:{MUTED}">{ic(P["shield"], 14, FAINT)}Only the folders the device’s policy shares</span>'
    content = browser + f'<div style="width:340px;flex-shrink:0;display:flex;flex-direction:column;gap:12px">{trans}{rules}</div>'
    return board('8F · Files: only the policy’s roots, SHA-256 after each transfer', side('Devices'),
                 pane(['Devices', 'SL-GW-0141'], dev_page(GW_HEAD, GW_CAPS, 'Files', bar(left, f'{LIVE}'), content), project=SL, lbl='Device'))


# --- 8G · Forwards, and a serial console for a board on the gateway ------------------------------------------------------

def forwards():
    rows = [('8080', 'localhost:80', 'lightd dashboard', '2.4 MB', '6', True, True),
            ('5020', '192.168.1.40:502', 'Modbus PLC, feeder 4', '88 KB', '1', False, True),
            ('1883', 'localhost:1883', 'Local MQTT broker', '1.1 MB', '2', False, True)]
    cols = 'grid-template-columns:120px minmax(0,1fr) 64px 84px 76px'
    body = f'<div style="display:grid;{cols};gap:14px;align-items:center;height:34px;border-bottom:1px solid {LINE};color:{FAINT};font-size:12px"><span>Your laptop</span><span>Goes to</span><span>Bytes</span><span>Connections</span><span style="text-align:right">Browser</span></div>'
    for lp, dest, name, b, c, http_open, live in rows:
        body += (f'<div style="display:grid;{cols};gap:14px;align-items:center;height:58px;border-bottom:1px solid rgba(255,255,255,.04)">'
                 f'<span class="mono" style="color:{INK};font-size:12.5px;white-space:nowrap">localhost:{lp}</span>'
                 f'<div style="display:flex;flex-direction:column;gap:3px;min-width:0"><span class="mono" style="color:{TEXT};white-space:nowrap">{dest}</span><span style="color:{FAINT};font-size:12px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{name}</span></div>'
                 f'<span class="n" style="color:{SOFT}">{b}</span><span class="n" style="color:{SOFT}">{c}</span>'
                 f'<span style="display:flex;justify-content:flex-end;align-items:center;gap:8px">{btn("Open", icon="link") if http_open else "<span style=color:#62666d;font-size:12px>Off</span>"}</span></div>')
    table = panel('Forwards', body, desc='Only destinations the device’s policy lists, the PLC on its LAN included.', right=btn('New forward', True, 'plus'), pad='8px 20px 6px',
                  foot=f'{ic(P["globe"], 13, FAINT)}<span style="color:{MUTED};font-size:12.5px">Browser links are off by default. The link asks for a Floor sign-in.</span><span class="mono" style="margin-left:auto;color:{FAINT}">7f3a.connect.yarrel.io</span>')
    cli = panel('From your laptop', code_line('floor connect forward sl/SL-GW-0141 8080:localhost:80 5020:192.168.1.40:502') + '<div style="height:8px"></div>' + code_line('floor connect serial sl/SL-GW-0141 /dev/ttyUSB0 --baud 115200') + '<div style="height:8px"></div>' + code_line('ssh pi@SL-GW-0141.sl.floor') + f'<div style="margin-top:8px;color:{FAINT};font-size:12px">ssh works after <span class="mono">floor connect ssh-config sl</span>, which adds a ProxyCommand.</div>', pad='10px 20px 16px')
    boot = [t(T_DIM, 'ESP-ROM:esp32s3-20210327'), 'rst:0x1 (POWERON),boot:0x8 (SPI_FAST_FLASH_BOOT)', t(T_DIM, 'load:0x3fce3810,len:0x178c'),
            f'I (24) boot: ESP-IDF v5.2.1 2nd stage bootloader', 'I (31) boot: chip revision: v0.2', f'I (88) app: SL pole controller {t(T_GRN, "2.4.1")}',
            'I (412) mesh: scanning 3 channels', f'{t(T_AMB, "W (1880) mesh: no parent, retry in 5 s")}', 'I (6904) mesh: joined via SL-PC-0216', f'I (7011) floor: {t(T_GRN, "link up")}',
            f'{t(T_GRN, "&gt;")} ']
    ser = dark_pane('Serial · bench board on ttyUSB0', f'<span class="mono">115200 8N1</span>{ic(P["pause"], 12, T_DIM, 2)}', boot)
    serp = (f'<div style="border:1px solid {LINE};border-radius:12px;background:rgba(255,255,255,.018);padding:14px 16px;display:flex;flex-direction:column;gap:12px;flex:1;min-height:0">'
            f'<div style="display:flex;align-items:center;gap:8px"><span style="color:{INK};font-weight:600;font-size:13.5px">Serial</span>'
            f'<span style="margin-left:auto;display:flex;gap:8px">{sel("Port", "/dev/ttyUSB0", mono=True)}{sel("Baud", "115200", mono=True)}</span></div>'
            f'<div style="flex:1;min-height:0;display:flex">{ser}</div></div>')
    left = f'<span style="display:flex;align-items:center;gap:8px;color:{MUTED}">{ic(P["plug"], 14, FAINT)}Every forward is a stream inside this session, and closes with it</span>'
    content = (f'<div style="flex:1;min-width:0;display:flex;flex-direction:column;gap:12px">{table}{cli}</div>'
               f'<div style="width:430px;flex-shrink:0;display:flex">{serp}</div>')
    return board('8G · Forwards to the device or its LAN, and a serial console', side('Devices'),
                 pane(['Devices', 'SL-GW-0141'], dev_page(GW_HEAD, GW_CAPS, 'Forward', bar(left, LIVE), content), project=SL, lbl='Device'))


# --- 8H · Project › Connect: live sessions with End, and history ---------------------------------------------------------

def connect_tabs(cur):
    return utabs([('Live', '3'), 'History', 'Policy'], cur)


def sessions():
    kinds = {'Shell': ('term', GREEN), 'Console': ('cpu', '#e9b45a'), 'Forward': ('plug', '#9aa4ff'), 'Files': ('folder', SOFT), 'Serial': ('cpu', SOFT), 'ssh': ('key', SOFT)}
    live = [('SK', 'Sara Khan', 'Owner', 'SL-GW-0141', 'Shell, Logs', 'Pole 0217 stale', '12 min', 'Idle 1:42'),
            ('SK', 'Sara Khan', 'Owner', 'SL-PC-0215', 'Console', 'Pole 0217 stale', '6 min', ''),
            ('ZN', 'Zara Naqvi', 'Developer', 'SL-GW-0098', 'Logs', 'Feeder 4 voltage', '3 min', '')]
    lh = ''
    for av, who, role, dev, caps, why, ln, idle in live:
        lh += (f'<div style="display:grid;grid-template-columns:200px 120px 130px minmax(0,1fr) 120px 100px;gap:14px;align-items:center;height:50px;border-bottom:1px solid rgba(255,255,255,.04)">'
               f'<span style="display:flex;align-items:center;gap:10px">{avatar(av, 24)}<span style="display:flex;flex-direction:column;gap:1px"><span style="color:{TEXT}">{who}</span><span style="color:{FAINT};font-size:12px">{role}</span></span></span>'
               f'<span class="mono" style="color:{SOFT};font-size:12px">{dev}</span><span style="color:{SOFT}">{caps}</span>'
               f'<span style="color:{MUTED};white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{why}</span>'
               f'<span style="display:flex;flex-direction:column;gap:1px"><span class="n" style="color:{TEXT}">{ln}</span><span style="color:#e9b45a;font-size:12px">{idle}</span></span>'
               f'<span style="display:flex;justify-content:flex-end">{btn("End", danger=True)}</span></div>')
    livep = panel('Live now', lh, right=rec_pill(), pad='4px 20px 6px')
    hist = [('AR', 'Ahmed Raza', 'SL-GW-0098', 'Shell', 'Disk full on /var', 'Today 14:22', '26 min', 'By Ahmed'),
            ('AR', 'Ahmed Raza', 'SL-GW-0141', 'Forward', '5000 camera snapshots', 'Today 16:10', '30 min', 'Max length'),
            ('FS', 'Floor support', 'SL-GW-0112', 'Shell', 'Ticket #4182, agent crash', 'Dec 10 11:05', '18 min', 'Ended'),
            ('ZN', 'Zara Naqvi', 'SL-PC-0188', 'Console', 'Relay chatter report', 'Dec 10 09:31', '9 min', 'Idle timeout'),
            ('SK', 'Sara Khan', 'SL-GW-0077', 'Shell', 'Agent update by hand', 'Dec 9 18:02', '—', 'No answer')]
    cols = 'grid-template-columns:200px 120px 110px minmax(0,1fr) 120px 80px 110px 70px'
    hh = f'<div style="display:grid;{cols};gap:14px;align-items:center;height:34px;border-bottom:1px solid {LINE};color:{FAINT};font-size:12px">' + ''.join(f'<span>{h}</span>' for h in ['Who', 'Device', 'Kind', 'Reason', 'Started', 'Length', 'Ended', '']) + '</div>'
    for av, who, dev, kind, why, st, ln, end in hist:
        i, c = kinds[kind]
        rp = f'<span style="display:flex;align-items:center;gap:6px;color:{MUTED}">{ic(P["play"], 11, MUTED, 1.8, MUTED)}Replay</span>' if kind in ('Shell', 'Console') and end != 'No answer' else ''
        hh += (f'<div style="display:grid;{cols};gap:14px;align-items:center;height:42px;border-bottom:1px solid rgba(255,255,255,.04)">'
               f'<span style="display:flex;align-items:center;gap:9px;color:{TEXT}">{avatar(av, 22)}{who}</span><span class="mono" style="color:{SOFT};font-size:12px">{dev}</span>'
               f'<span style="display:flex;align-items:center;gap:7px;color:{SOFT}">{ic(P[i], 13, c)}{kind}</span><span style="color:{MUTED};white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{why}</span>'
               f'<span class="n" style="color:{MUTED}">{st}</span><span class="n" style="color:{MUTED}">{ln}</span>'
               f'<span style="color:{RED if end == "No answer" else MUTED};font-size:12.5px">{end}</span><span style="display:flex;justify-content:flex-end">{rp}</span></div>')
    histp = panel('Recent', hh, right=btn('All history', icon='right'), pad='4px 20px 6px')
    stats = (stat('Live now', 'term', '3', 'sessions', '2 people on 3 devices', tag=badge('Live', 'green'))
             + stat('This week', 'clock', '38', 'sessions', '11 people, 19 devices')
             + stat('Average length', 'watch', '14', 'min', 'Longest 58 min, SL-GW-0098')
             + stat('Refused this week', 'ban', '4', 'requests', '3 by device policy, 1 no answer'))
    head = page_title('Connect', 'Every shell, console, forward and file transfer on Street Lights devices.', btn('Connect to a device', True, 'term'))
    bd = f'''<div style="flex:1;min-height:0;padding:22px 24px 18px 28px;display:flex;flex-direction:column;gap:14px">
      {head}{connect_tabs('Live')}
      <div style="display:grid;grid-template-columns:repeat(4,1fr);gap:12px">{stats}</div>
      {livep}{histp}
    </div>'''
    return board('8H · Project › Connect: live sessions with End, and history', side('Connect'), pane(['Connect'], bd, project=SL, lbl='Connect'))


# --- 8I · Replay a recorded session, with speed and search -----------------------------------------------------------------

def replay():
    hl = lambda s: f'<span style="background:#3a3115;color:#f1d08a;border-radius:3px">{s}</span>'  # noqa: E731
    lines = [prompt('df -h /var', 'sl-gw-0098'), t(T_DIM, 'Filesystem      Size  Used Avail Use% Mounted on'), f'/dev/mmcblk0p2   29G   29G     0 {t(T_RED, "100%")} /',
             prompt('sudo du -sh /var/log/* | sort -h | tail -3', 'sl-gw-0098'), f'{t(T_DIM, "1.1G")}  /var/log/journal', f'{t(T_DIM, "3.4G")}  /var/log/lightd', f'{t(T_AMB, "21G ")}  /var/log/{hl("mesh-trace")}',
             prompt(f'ls /var/log/{hl("mesh-trace")} | head -3', 'sl-gw-0098'), 'trace-2026-11-02.bin  trace-2026-11-03.bin  trace-2026-11-04.bin',
             prompt('sudo journalctl --vacuum-size=200M', 'sl-gw-0098'), 'Vacuuming done, freed 912.0M of archived journals.',
             prompt(f'sudo rm /var/log/{hl("mesh-trace")}/trace-2026-11-*.bin', 'sl-gw-0098')]
    marks = [(16, True), (31, True), (52, False), (67, True), (82, False)]
    scrub = ''.join(f'<span style="position:absolute;left:{p}%;top:6px;width:3px;height:16px;border-radius:2px;background:{"#f1d08a" if hit else T_DIM}"></span>' for p, hit in marks)
    foot_html = f'''<div style="flex-shrink:0;border-top:1px solid {T_LINE};background:{T_BAR};padding:10px 16px 12px;display:flex;flex-direction:column;gap:8px">
        <div style="position:relative;height:28px"><div style="position:absolute;left:0;right:0;top:12px;height:4px;border-radius:99px;background:#24262b"></div>
          <div style="position:absolute;left:0;width:68%;top:12px;height:4px;border-radius:99px;background:{T_GRN}"></div>{scrub}
          <span style="position:absolute;left:calc(68% - 7px);top:7px;width:14px;height:14px;border-radius:99px;background:#ffffff;box-shadow:0 1px 3px rgba(0,0,0,.5)"></span></div>
        <div style="display:flex;align-items:center;gap:10px;font-size:12px;color:{T_DIM}">
          <span style="width:30px;height:30px;border-radius:99px;background:{T_FG};display:flex;align-items:center;justify-content:center">{ic(P["pause"], 13, T_BG, 2.4)}</span>
          <span class="mono" style="color:{T_FG};margin-right:6px">17:41 / 26:02</span>{dchip("0.5×")}{dchip("1×")}{dchip("2×", True)}{dchip("4×")}<span style="margin-left:8px;color:{T_FG}">Skip idle</span>
          <span style="margin-left:auto;display:flex;align-items:center;gap:6px">{ic(P["download"], 13, T_DIM, 2)}.cast</span></div>
      </div>'''
    sbox = (f'<span style="height:26px;display:flex;align-items:center;gap:6px;padding:0 8px;border-radius:6px;background:#1c1e22;border:1px solid {T_LINE};color:{T_FG}">'
            f'{ic(P["search"], 12, T_DIM, 2)}<span class="mono">mesh-trace</span><span style="color:{T_DIM};margin-left:8px">3 of 4</span></span>')
    main = terminal(lines, [('Recording · 14:22', True)], sbox + '<span>SL-GW-0098</span>', cursor=True, foot_html=foot_html)
    steps = [('14:22:10', 'df -h /var', False), ('14:24:51', 'du -sh /var/log/*', False), ('14:28:03', 'ls /var/log/mesh-trace', False),
             ('14:33:40', 'journalctl --vacuum-size=200M', False), ('14:39:43', 'rm /var/log/mesh-trace/trace-2026-11-*.bin', True),
             ('14:44:12', 'lightctl set trace.max_mb 500', False), ('14:47:58', 'exit', False)]
    sh = ''.join(f'<div style="display:flex;gap:12px;align-items:flex-start;padding:9px 10px;margin:0 -10px;border-radius:8px;{"background:rgba(255,255,255,.05)" if i == 4 else ""}">'
                 f'<span class="n mono" style="color:{FAINT};padding-top:1px">{ts}</span><div style="display:flex;flex-direction:column;gap:5px;min-width:0">'
                 f'<span class="mono" style="color:{INK if i == 4 else TEXT};white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{c}</span>'
                 + (f'<span>{badge("sudo, deleted files", "amber", False)}</span>' if flag else '') + '</div></div>' for i, (ts, c, flag) in enumerate(steps))
    cmds = panel('Commands', sh, right=f'<span style="color:{FAINT};font-size:12px">7 typed</span>', pad='4px 20px 10px')
    meta = panel('Session', kv([('Who', 'Ahmed Raza, Developer'), ('Reason', 'Disk full on /var'), ('When', 'Today 14:22, 26 min'), ('Ended', 'By Ahmed Raza'), ('Kept until', 'Jan 10, 30 days')]), pad='4px 20px 6px')
    head = (f'<div style="display:flex;align-items:center;gap:12px"><span style="color:{INK};font-size:22px;font-weight:600;letter-spacing:-.025em">Disk full on /var</span>{badge("Recorded", "grey")}'
            f'<span class="mono" style="color:{FAINT};font-size:12px">session 6c1e · SL-GW-0098</span><span style="margin-left:auto;display:flex;gap:8px">{btn("Copy link", icon="link")}{btn("Open the device", icon="term")}</span></div>')
    bd = f'''<div style="flex:1;min-height:0;padding:22px 24px 20px 28px;display:flex;flex-direction:column;gap:16px">
      {head}
      <div style="flex:1;min-height:0;display:grid;grid-template-columns:minmax(0,1fr) 340px;gap:14px">
        <div style="min-height:0;display:flex;flex-direction:column">{main}</div>
        <div style="min-height:0;display:flex;flex-direction:column;gap:12px">{cmds}{meta}</div>
      </div>
    </div>'''
    return board('8I · Replay a recorded session, with speed and search', side('Connect'), pane(['Connect', 'History', 'Disk full on /var'], bd, project=SL, lbl='Session'))


# --- 8J · Project › Connect › Policy ------------------------------------------------------------------------------------------

def policy():
    Y = ic(P['check'], 14, GREEN, 2.2)
    N = '<span style="color:#3a3d43">—</span>'
    tok = f'<span style="color:{MUTED};font-size:12px">With connect:read</span>'
    sup = f'<span style="color:{MUTED};font-size:12px">If allowed</span>'
    rows = [('Live and stored logs, diagnostics', [Y, Y, tok, Y]), ('Microcontroller commands, variables', [Y, Y, Y, Y]),
            ('Shell, exec, serial', [Y, toggle(False), N, sup]), ('Files, forward, ssh proxy', [Y, toggle(True), N, sup]),
            ('Edit this policy, end others’ sessions', [Y, N, N, Y])]
    cols = 'grid-template-columns:minmax(0,1fr) 90px 110px 120px 110px'
    mat = f'<div style="display:grid;{cols};align-items:center;height:36px;border-bottom:1px solid {LINE};color:{FAINT};font-size:12px"><span>Capability</span>' + ''.join(f'<span style="text-align:center">{h}</span>' for h in ['Owner', 'Developer', 'Service token', 'Floor support']) + '</div>'
    for r, cells in rows:
        mat += (f'<div style="display:grid;{cols};align-items:center;height:42px;border-bottom:1px solid rgba(255,255,255,.04)"><span style="color:{TEXT}">{r}</span>'
                + ''.join(f'<span style="display:flex;justify-content:center">{c}</span>' for c in cells) + '</div>')
    matrix = panel('Who can do what', mat, desc='The narrowest of three wins: this policy, the person’s role, and the device’s own policy file.', right=sel('Applies to', 'All devices'), pad='6px 20px 6px')

    def row(title, desc, ctrl, last=False):
        return (f'<div style="display:flex;align-items:center;gap:24px;padding:10px 0;{"" if last else "border-bottom:1px solid rgba(255,255,255,.04)"}">'
                f'<div style="display:flex;flex-direction:column;gap:3px;min-width:0"><span style="color:{INK};font-weight:500">{title}</span><span style="color:{MUTED};font-size:12.5px;line-height:1.45">{desc}</span></div>'
                f'<span style="margin-left:auto;flex-shrink:0">{ctrl}</span></div>')
    rules = panel('Session rules', row('Ask for a reason', 'Shown in the session list and the audit log.', toggle(True))
                  + row('Longest session', 'Default 2 hours.', sel('', '2 hours'))
                  + row('Close when idle for', 'A countdown shows in the last 2 minutes.', sel('', '15 min'))
                  + row('Record shells and consoles', 'Kept 30 days. Not possible for ssh proxy, which is encrypted end to end.', toggle(True), True),
                  pad='2px 20px 4px', foot=f'<span style="color:{FAINT};font-size:12px">2 unsaved changes</span><span style="margin-left:auto;display:flex;gap:8px">{btn("Discard")}{btn("Save", True)}</span>')
    labels = ''.join(f'<div style="display:flex;align-items:center;gap:10px;padding:11px 0;{"border-top:1px solid rgba(255,255,255,.04)" if i else ""}">'
                     f'<span class="mono" style="height:22px;display:inline-flex;align-items:center;padding:0 8px;border-radius:6px;background:rgba(255,255,255,.05);color:{TEXT};font-size:12px">{l}</span>'
                     f'<span style="color:{MUTED};font-size:12.5px">{d}</span></div>' for i, (l, d) in enumerate([('site=lahore', 'Developers get shell'), ('channel=beta', 'Developers get files and forward'), ('everything else', 'As in the table')]))
    scope = panel('By device label', labels, right=btn('Add rule', icon='plus'), pad='2px 20px 8px')
    staff = panel('Floor support', f'''<div style="display:flex;align-items:flex-start;gap:14px"><span style="color:{MUTED};font-size:12.5px;line-height:1.5">Let Floor’s own staff open sessions on your devices while helping with a ticket. Every session is recorded and shows in your history.</span>{toggle(False)}</div>''', pad='12px 20px 16px')
    agent = panel('On the device', kv([('Linux', 'floor-agent 0.2 or later, --connect'), ('ESP32, nRF91', 'Floor C SDK, floor_console'), ('Its own policy', '/etc/floor/connect.toml'), ('Open ports', 'None, it dials out')]), pad='4px 20px 6px')
    head = page_title('Connect', 'Every shell, console, forward and file transfer on Street Lights devices.', btn('Connect to a device', True, 'term'))
    bd = f'''<div style="flex:1;min-height:0;padding:22px 24px 18px 28px;display:flex;flex-direction:column;gap:14px">
      {head}{connect_tabs('Policy')}
      <div style="flex:1;min-height:0;display:grid;grid-template-columns:minmax(0,1fr) 360px;gap:14px;align-items:start">
        <div style="display:flex;flex-direction:column;gap:12px">{matrix}{rules}</div>
        <div style="display:flex;flex-direction:column;gap:12px">{scope}{staff}{agent}</div>
      </div>
    </div>'''
    return board('8J · Project › Connect › Policy: who can do what', side('Connect'), pane(['Connect', 'Policy'], bd, project=SL, lbl='Connect policy'))


# --- 8K · Devices list with a Connect column ----------------------------------------------------------------------------------

def devices():
    devs = [('SL-GW-0141', 'Gateway', 'server', GREEN, 'Online', 'agent 0.3.1', 'now', ('session', 'Sara Khan', 'SK')),
            ('SL-GW-0098', 'Gateway', 'server', GREEN, 'Online', 'agent 0.3.1', 'now', ('session', 'Zara Naqvi', 'ZN')),
            ('SL-GW-0112', 'Gateway', 'server', GREEN, 'Online', 'agent 0.3.0', '12 s ago', ('ok', 'Shell, Logs, Files, Forward', '')),
            ('SL-GW-0077', 'Gateway', 'server', GREEN, 'Online', 'agent 0.1.4', '40 s ago', ('off', 'Needs agent 0.2', '')),
            ('SL-PC-0215', 'Pole controller', 'cpu', '#e9b45a', 'Online', 'fw 2.4.1', 'now', ('session', 'Sara Khan', 'SK')),
            ('SL-PC-0216', 'Pole controller', 'cpu', '#e9b45a', 'Online', 'fw 2.4.1', '3 s ago', ('ok', 'Console, Logs, Variables', '')),
            ('SL-PC-0217', 'Pole controller', 'cpu', '#e9b45a', 'Offline', 'fw 2.4.1', '2 h ago', ('offline', 'When it’s back', '')),
            ('SL-PC-0218', 'Pole controller', 'cpu', '#e9b45a', 'Online', 'fw 2.3.9', '8 s ago', ('ok', 'Console, Logs', '')),
            ('SL-CAM-004', 'Camera box', 'camera', '#9aa4ff', 'Online', 'agent 0.3.1', '1 s ago', ('off', 'Turned off in its policy', '')),
            ('SL-MTR-031', 'Meter', 'gauge', SOFT, 'Online', 'fw 1.0.2', '30 s ago', ('off', 'SDK has no console', ''))]
    cols = 'grid-template-columns:minmax(0,1fr) 140px 110px 120px 100px 300px'
    hd = ''.join(f'<span>{h}</span>' for h in ['Device', 'Type', 'Status', 'Software', 'Last seen', 'Connect'])
    body = f'<div style="display:grid;{cols};gap:14px;align-items:center;height:36px;padding:0 20px;border-bottom:1px solid {LINE};color:{FAINT};font-size:12px">{hd}</div>'
    for i, (n, ty, icn, c, st, sw, seen, (cs, ctext, av)) in enumerate(devs):
        hover = i == 2
        stc = f'<span style="display:flex;align-items:center;gap:7px;color:{SOFT if st == "Online" else MUTED}"><span style="width:7px;height:7px;border-radius:99px;background:{GREEN if st == "Online" else "#3a3d43"}"></span>{st}</span>'
        if cs == 'session':
            cc = f'<span style="display:flex;align-items:center;gap:8px">{badge("In session", "green")}{avatar(av, 20)}<span style="color:{SOFT}">{ctext}</span></span>'
        elif cs == 'ok':
            cc = (f'<span style="display:flex;align-items:center;gap:8px;width:100%"><span style="display:flex;align-items:center;gap:7px;color:{SOFT}">{ic(P["term"], 13, GREEN)}Available</span>'
                  f'<span style="color:{FAINT};font-size:12px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{ctext}</span>'
                  + (f'<span style="margin-left:auto">{btn("Connect", True, "term")}</span>' if hover else '') + '</span>')
        elif cs == 'offline':
            cc = f'<span style="display:flex;align-items:center;gap:7px;color:{FAINT}">{ic(P["wifi"], 13, FAINT)}Offline<span style="font-size:12px">· {ctext}</span></span>'
        else:
            cc = f'<span style="display:flex;align-items:center;gap:7px;color:{FAINT}">{ic(P["ban"], 13, "#3a3d43")}Off<span style="font-size:12px">· {ctext}</span></span>'
        body += (f'<div style="display:grid;{cols};gap:14px;align-items:center;height:52px;padding:0 20px;border-bottom:1px solid rgba(255,255,255,.04);{"background:rgba(255,255,255,.03)" if hover else ""}">'
                 f'<span style="display:flex;align-items:center;gap:10px">{icon_tile(icn, c, 26)}<span class="mono" style="color:{INK};font-size:12.5px">{n}</span></span>'
                 f'<span style="color:{SOFT}">{ty}</span>{stc}<span class="mono" style="color:{MUTED};font-size:12px">{sw}</span><span class="n" style="color:{MUTED}">{seen}</span>{cc}</div>')
    filt = (f'<div style="display:flex;align-items:center;gap:8px">{seg(["All", "Online", "Offline"], "All")}{sel("Type", "Any")}{sel("Connect", "Any")}'
            f'<span style="height:30px;width:240px;display:inline-flex;align-items:center;gap:8px;padding:0 10px;border-radius:8px;border:1px solid rgba(255,255,255,.09);background:rgba(255,255,255,.025);color:{FAINT}">{ic(P["search"], 13, FAINT, 2)}Search devices</span>'
            f'<span style="margin-left:auto;display:flex;gap:8px">{btn("Claim codes", icon="key")}{btn("Add device", True, "plus")}</span></div>')
    table = f'<div style="border:1px solid {LINE};border-radius:12px;background:rgba(255,255,255,.018);box-shadow:0 1px 2px rgba(0,0,0,.25);overflow:hidden">{body}</div>'
    head = page_title('Devices', '42 devices in Street Lights · 38 online · 3 in a Connect session')
    bd = f'''<div style="flex:1;min-height:0;padding:24px 24px 20px 28px;display:flex;flex-direction:column;gap:16px">{head}{filt}{table}</div>'''
    return board('8K · Devices list: a Connect column', side('Devices'), pane(['Devices'], bd, project=SL, lbl='Devices'))


# --- 8L · ⌘K: connect to any device ----------------------------------------------------------------------------------------

def picker():
    base = sessions()
    devs = [('SL-GW-0141', 'Gateway · Canal Road', 'server', GREEN, 'Shell', 'Online', True),
            ('SL-GW-0098', 'Gateway · Mall Road', 'server', GREEN, 'Shell', 'Zara Naqvi is in a session', False),
            ('SL-PC-0215', 'Pole controller · Canal Road 15', 'cpu', '#e9b45a', 'Console', 'Online', False),
            ('SL-PC-0217', 'Pole controller · Canal Road 17', 'cpu', '#e9b45a', 'Console', 'Last seen 2 h ago', False),
            ('SL-CAM-004', 'Camera box · Depot gate', 'camera', '#9aa4ff', 'Off', 'Turned off in its policy', False)]
    dh = ''.join(f'<div style="height:44px;display:flex;align-items:center;gap:12px;padding:0 10px;border-radius:8px;{"background:rgba(255,255,255,.06)" if cur else ""}">'
                 f'{icon_tile(i, c, 28)}<div style="display:flex;flex-direction:column;gap:1px;min-width:0"><span class="mono" style="color:{INK if k != "Off" and not s.startswith("Last") else MUTED};font-size:12.5px">{n}</span><span style="color:{FAINT};font-size:12px">{d}</span></div>'
                 f'<span style="margin-left:auto;display:flex;align-items:center;gap:10px">'
                 f'<span style="display:flex;align-items:center;gap:6px;color:{MUTED};font-size:12px"><span style="width:6px;height:6px;border-radius:99px;background:{GREEN if s == "Online" else ("#e9b45a" if "session" in s else "#3a3d43")}"></span>{s}</span>'
                 f'{chip(k)}{"<span class=k>↵</span>" if cur else ""}</span></div>' for n, d, i, c, k, s, cur in devs)
    inner = (f'<div style="height:48px;display:flex;align-items:center;gap:10px;padding:0 12px;border-bottom:1px solid {LINE};margin:-6px -6px 6px">'
             f'<span style="height:24px;display:flex;align-items:center;gap:6px;padding:0 8px;border-radius:6px;background:rgba(76,195,138,.12);color:#6fe0ac;font-size:12px;font-weight:500">{ic(P["term"], 12, "#6fe0ac", 2)}Connect</span>'
             f'<span style="color:{INK};font-size:14px">sl-</span><span style="width:1.5px;height:16px;background:{INK}"></span><span class="k" style="margin-left:auto">esc</span></div>'
             f'<div style="height:26px;display:flex;align-items:center;padding:0 10px;color:{FAINT};font-size:12px">Devices in Street Lights</div>{dh}{SEP}'
             f'<div style="height:34px;display:flex;align-items:center;gap:10px;padding:0 10px;color:{SOFT}">{ic(P["play"], 13, MUTED, 1.8, MUTED)}Replay a recorded session</div>'
             f'<div style="height:34px;display:flex;align-items:center;gap:10px;padding:0 10px;color:{SOFT}">{ic(P["copy"], 13, MUTED)}Copy <span class="mono" style="color:{TEXT}">floor connect sl/SL-GW-0141</span></div>'
             f'<div style="height:40px;display:flex;align-items:center;gap:14px;padding:0 10px;margin:6px -6px -6px;border-top:1px solid {LINE};color:{FAINT};font-size:12px">'
             f'<span style="display:flex;gap:6px;align-items:center"><span class="k">↑</span><span class="k">↓</span>move</span><span style="display:flex;gap:6px;align-items:center"><span class="k">↵</span>open the Connect tab</span>'
             f'<span style="display:flex;gap:6px;align-items:center"><span class="k">⌘</span><span class="k">↵</span>shell in a new tab</span></div>')
    ov = '<div style="position:absolute;inset:0;background:rgba(4,5,6,.55);z-index:4"></div>' + popover(430, 150, 620, inner)
    return base.replace('8H · Project › Connect: live sessions with End, and history', '8L · ⌘K: connect to any device').replace('\n</div>\n</x-dc>', ov + '\n</div>\n</x-dc>', 1)


# --- 8M · States: offline, ringing, no answer, refused, ended ----------------------------------------------------------------

def states():
    ring = (f'<span style="position:relative;width:48px;height:48px;display:flex;align-items:center;justify-content:center">'
            f'<span style="position:absolute;inset:-10px;border-radius:99px;border:1.5px solid rgba(76,195,138,.25)"></span><span style="position:absolute;inset:-22px;border-radius:99px;border:1.5px solid rgba(76,195,138,.12)"></span>'
            f'<span style="width:48px;height:48px;border-radius:14px;background:rgba(76,195,138,.1);border:1px solid rgba(76,195,138,.3);display:flex;align-items:center;justify-content:center">{ic(P["radio"], 22, GREEN)}</span></span>')

    def cell(tag, icon_html, title, desc, actions, extra=''):
        return (f'<div style="border:1px solid {LINE};border-radius:12px;background:rgba(255,255,255,.018);display:flex;flex-direction:column;overflow:hidden">'
                f'<div style="height:40px;display:flex;align-items:center;padding:0 16px;border-bottom:1px solid {LINE};color:{MUTED};font-size:12px"><span class="mono" style="font-size:11.5px">{tag}</span></div>'
                f'<div style="flex:1;display:flex;flex-direction:column;align-items:center;justify-content:center;text-align:center;gap:12px;padding:20px 40px">'
                f'{icon_html}<span style="color:{INK};font-size:15px;font-weight:600;letter-spacing:-.01em;margin-top:4px">{title}</span>'
                f'<span style="color:{MUTED};line-height:1.55;max-width:330px">{desc}</span>{extra}<div style="display:flex;gap:8px;margin-top:4px">{actions}</div></div></div>')
    prog = (f'<div style="width:220px;display:flex;flex-direction:column;gap:6px"><div style="height:4px;border-radius:99px;background:rgba(255,255,255,.07)"><div style="width:30%;height:100%;border-radius:99px;background:{GREEN}"></div></div>'
            f'<span class="n" style="color:{FAINT};font-size:12px">6 of 20 s</span></div>')
    cells = (cell('ringing', ring, 'Calling SL-GW-0141', 'Floor rang the device over MQTT. It answers by dialling back, usually in under 2 s.', btn('Cancel'), prog)
             + cell('offline', halo('wifi', FAINT), 'SL-PC-0217 is offline', 'Last seen 2 h ago on the mesh. Its stored logs from the last 7 days are still here.', btn('Tell me when it’s back', True, 'bell') + btn('Stored logs', icon='docs'))
             + cell('no_answer', halo('clock', '#e9b45a'), 'SL-GW-0077 didn’t answer', 'It’s online but didn’t dial back in 20 s. It runs floor-agent 0.1.4, and Connect needs 0.2.', btn('Update with a release', True, 'release') + btn('Try again'))
             + cell('refused', halo('shield', FAINT), 'The device said no to a shell', 'SL-CAM-004’s own policy turns shells off. Floor can’t change that remotely; ship a new policy file with a release.', btn('Open its logs', True, 'docs') + btn('How device policy works', icon='docs'), f'<span class="mono" style="color:{FAINT};font-size:12px">/etc/floor/connect.toml · shell = false</span>')
             + cell('ended · idle', halo('pause', FAINT), 'Closed after 15 idle minutes', 'The last output stays here. The session was recorded and is in the project’s history.', btn('Open a new session', True, 'term') + btn('Replay', icon='play'))
             + cell('ended · by owner', halo('users', FAINT), 'Sara Khan ended this session', 'Owners can end anyone’s session. Ask Sara if you still need the shell.', btn('Back to the device', True, 'right')))
    rules = ''.join(f'<span style="display:flex;align-items:center;gap:8px;color:{MUTED}">{ic(P["check"], 13, GREEN, 2)}{r}</span>' for r in ['Say why it can’t open, and whose rule it was', 'Give the one thing to do next', 'Keep the last output on screen when a session ends'])
    body = f'''<div style="width:1440px;height:900px;box-sizing:border-box;padding:40px;background:#0b0c0d;font-family:Inter,system-ui,sans-serif;font-size:13px;color:{TEXT};display:flex;flex-direction:column;gap:22px">
      <div style="display:flex;flex-direction:column;gap:10px"><span style="color:{INK};font-size:22px;font-weight:600;letter-spacing:-.02em">Connect states</span><div style="display:flex;gap:24px">{rules}</div></div>
      <div style="flex:1;display:grid;grid-template-columns:repeat(3,1fr);grid-template-rows:1fr 1fr;gap:14px">{cells}</div>
    </div>'''
    from gen_r4 import head, tail
    return head('8M · Connect states: ringing, offline, no answer, refused, ended') + body + tail()


# =================================================================================================================
# Round 8, simplified (2026-12-11). Ali: "too complex". Connect is used from the floor CLI and Floor MCP, so the
# console only gets: a Connect button on the device page, a plain terminal (or an ESP32 console with its logs under
# it), sessions as rows in the audit log with a replay, and a few states. Everything else stays CLI and MCP.
# =================================================================================================================

from gen_r6 import area  # noqa: E402

P.update({'back': 'M15 6l-6 6 6 6', 'chev': 'M6 9l6 6 6-6'})
CLI_CMD = 'floor connect sl/SL-GW-0141'
DEV_TABS2 = ['Overview', 'Telemetry', 'Config', 'Commands']


def spinner(size=14, color='#04140b', sw=2.4):
    return (f'<svg width="{size}" height="{size}" viewBox="0 0 24 24" style="display:block;flex-shrink:0"><circle cx="12" cy="12" r="9" fill="none" stroke="{color}" stroke-opacity=".25" stroke-width="{sw}"/>'
            f'<path d="M21 12a9 9 0 0 0-9-9" fill="none" stroke="{color}" stroke-width="{sw}" stroke-linecap="round"/></svg>')


def connect_btn(label='Connect', dim=False, busy=False):
    if dim:
        return (f'<span style="height:32px;display:inline-flex;align-items:center;gap:7px;padding:0 15px;border-radius:99px;white-space:nowrap;'
                f'background:rgba(255,255,255,.04);border:1px solid rgba(255,255,255,.06);color:#62666d">{ic(P["term"], 14, "#62666d", 2)}{label}</span>')
    i = spinner(14) if busy else ic(P['term'], 14, '#04140b', 2)
    return (f'<span style="height:32px;display:inline-flex;align-items:center;gap:7px;padding:0 15px;border-radius:99px;white-space:nowrap;'
            f'background:#4cc38a;color:#04140b;font-weight:500;box-shadow:inset 0 1px 0 rgba(255,255,255,.25)">{i}{label}</span>')


def icon_btn(icon, size=32):
    return (f'<span style="width:{size}px;height:{size}px;flex-shrink:0;display:inline-flex;align-items:center;justify-content:center;border-radius:99px;'
            f'border:1px solid rgba(255,255,255,.1);background:rgba(255,255,255,.03)">{ic(P[icon], 14, SOFT, 1.8)}</span>')


def tip(html, right=0, top=42):
    return (f'<span style="position:absolute;right:{right}px;top:{top}px;z-index:5;white-space:nowrap;padding:8px 11px;border-radius:9px;background:#17181a;'
            f'border:1px solid rgba(255,255,255,.1);box-shadow:0 14px 34px -10px rgba(0,0,0,.65);font-size:12px;color:{SOFT}">{html}</span>')


def rec_dot():
    return f'<span style="width:7px;height:7px;border-radius:99px;background:{RED};box-shadow:0 0 0 3px rgba(229,72,77,.16)"></span>'


def pprompt(cmd, user='pi', host='sl-gw-0141'):
    return f'{t(T_GRN, user + "@" + host, True)}{t(T_DIM, ":")}{t(T_BLU, "~")}{t(T_DIM, " $")} {t(T_FG, cmd)}'


CURSOR = f'<span style="display:inline-block;width:8px;height:15px;background:{T_FG};vertical-align:-3px"></span>'


def plain_term(lines, title='', right='', flex='1', fs=13, pad='16px 18px', foot_html=''):
    hd = dark_head(title, right) if title else ''
    return (f'<div style="flex:{flex};min-height:0;min-width:0;display:flex;flex-direction:column;border-radius:12px;overflow:hidden;background:{T_BG};border:1px solid {T_LINE};box-shadow:0 1px 2px rgba(0,0,0,.25)">'
            f'{hd}<div class="mono" style="flex:1;min-height:0;overflow:hidden;padding:{pad};font-size:{fs}px;line-height:1.7;color:{T_FG};white-space:pre">{"<br>".join(lines)}</div>{foot_html}</div>')


def cli_chip(cmd=CLI_CMD):
    return (f'<span style="height:30px;display:inline-flex;align-items:center;gap:8px;padding:0 6px 0 11px;border-radius:8px;border:1px solid rgba(255,255,255,.08);background:rgba(255,255,255,.02);white-space:nowrap">'
            f'<span style="color:{FAINT};font-size:12px">Or in your terminal</span><span class="mono" style="color:{TEXT};font-size:12px">{cmd}</span>'
            f'<span style="width:22px;height:22px;display:flex;align-items:center;justify-content:center">{ic(P["copy"], 12, MUTED)}</span></span>')


def session_bar(name, sub, right_extra=''):
    return (f'<div style="display:flex;align-items:center;gap:12px">{icon_btn("back", 30)}'
            f'<span class="mono" style="color:{INK};font-size:16px;font-weight:600;letter-spacing:-.015em">{name}</span>{badge("Connected", "green")}'
            f'<span style="color:{FAINT}">{sub}</span>'
            f'<span style="margin-left:auto;display:flex;align-items:center;gap:14px;color:{MUTED};font-size:12.5px">{right_extra}'
            f'<span style="display:flex;align-items:center;gap:7px">{rec_dot()}Recorded</span>{btn("End", danger=True)}</span></div>')


def sheet(title, body):
    from gen_r4 import head, tail
    return head(title) + (f'<div style="width:1440px;height:900px;box-sizing:border-box;padding:44px 48px;background:#0b0c0d;font-family:Inter,system-ui,sans-serif;'
                          f'font-size:13px;color:{TEXT};display:flex;flex-direction:column;gap:24px">{body}</div>') + tail()


# --- 8A · How Connect is used: the CLI and an AI agent through Floor MCP -----------------------------------------------

def how_it_works():
    left = [
        f'{t(T_DIM, "~ $")} {t(T_FG, "floor connect sl/SL-GW-0141")}',
        t(T_DIM, 'Confirm with your passkey in the browser … done'),
        f'{t(T_GRN, "Connected")} to SL-GW-0141 (Raspberry Pi 4) in 0.8 s. Recorded.',
        '',
        pprompt('systemctl is-active lightd'),
        'active',
        pprompt('exit'),
        t(T_DIM, 'Session ended after 3 min.'),
        '',
        f'{t(T_DIM, "~ $")} {t(T_FG, "floor connect logs sl/SL-GW-0141 --follow --level warn")}',
        f'{t(T_DIM, "17:02:09")}  {t(T_AMB, "WARN")}  {t(T_VIO, "mesh")}  SL-PC-0217 parent lost',
        f'{t(T_DIM, "17:03:40")}  {t(T_RED, "ERR ")}  {t(T_VIO, "mesh")}  SL-PC-0217 no route after 3 hops',
        '',
        f'{t(T_DIM, "~ $")} {t(T_FG, "floor connect cp sl/SL-GW-0141:/var/log/lightd.log .")}',
        f'lightd.log   2.1 MB   {t(T_GRN, "done")}',
        '',
        f'{t(T_DIM, "~ $")} {t(T_FG, "floor connect console sl/SL-PC-0215")}',
        f'{t(T_GRN, "&gt;", True)} status',
        'up 3d 2h · firmware 2.4.1 · rssi -71 dBm',
        f'{t(T_GRN, "&gt;", True)} {CURSOR}',
    ]
    tool = lambda name, args: f'  {t(T_GRN, "●")} {t(T_FG, "floor", True)} {t(T_DIM, "·")} {t(T_BLU, name)}  {t(T_DIM, args)}'  # noqa: E731
    res = lambda s: f'    {t(T_DIM, "└")} {s}'  # noqa: E731
    you = lambda s: f'{t(T_VIO, "›", True)} {t(T_FG, s, True)}'  # noqa: E731
    right = [
        you('Pole 17 on Canal Road is dark. Can you check its gateway?'),
        '',
        tool('device_logs', 'SL-GW-0141  level=warn  since=1h'),
        res('3 lines: SL-PC-0217 lost its parent, then no route'),
        tool('device_exec', 'SL-GW-0141  lightctl mesh route SL-PC-0217'),
        res(f'hop 2 SL-PC-0217 no ack  {t(T_RED, "exit 1")}'),
        '',
        t(T_FG, '  Pole 17 lost its mesh link at 17:02. Its neighbour SL-PC-0216'),
        t(T_FG, '  has a weak signal (-74 dBm). I can route it through SL-PC-0218.'),
        t(T_FG, '  Go ahead?'),
        '',
        you('Yes'),
        '',
        tool('device_exec', 'SL-GW-0141  lightctl mesh reroute SL-PC-0217 --via 0218'),
        res(f'route set, reply in 184 ms  {t(T_GRN, "exit 0")}'),
        '',
        t(T_FG, '  Done. Pole 17 answers again.'),
        '',
        f'{t(T_VIO, "›", True)} {CURSOR}',
    ]

    def col(icon, title, desc, term):
        return (f'<div style="flex:1;min-width:0;display:flex;flex-direction:column;gap:14px">'
                f'<div style="display:flex;align-items:center;gap:12px">{icon_tile(icon, GREEN, 34)}<div style="display:flex;flex-direction:column;gap:3px">'
                f'<span style="color:{INK};font-size:15px;font-weight:600;letter-spacing:-.01em">{title}</span><span style="color:{MUTED}">{desc}</span></div></div>{term}</div>')
    lfoot = (f'<div style="height:40px;flex-shrink:0;display:flex;align-items:center;gap:14px;padding:0 16px;border-top:1px solid {T_LINE};background:{T_BAR};color:{T_DIM};font-size:12px">'
             f'<span>Also</span>{"".join(f"<span class=mono style=color:{T_FG}>{c}</span>" for c in ["-- cmd", "forward", "serial", "ssh-config"])}</div>')
    rfoot = (f'<div style="height:40px;flex-shrink:0;display:flex;align-items:center;gap:8px;padding:0 16px;border-top:1px solid {T_LINE};background:{T_BAR};color:{T_DIM};font-size:12px">'
             f'<span style="white-space:nowrap">Set up once</span><span class="mono" style="color:{T_FG};white-space:nowrap">floor mcp config</span><span style="margin-left:auto;white-space:nowrap">Running commands is off until an owner turns it on</span></div>')
    cols = (col('term', 'From your terminal', 'The floor CLI opens a shell, follows logs, copies files.', plain_term(left, 'floor CLI', '<span>sara@laptop</span>', fs=13.5, foot_html=lfoot))
            + col('spark', 'From your AI agent', 'Floor MCP gives Claude Code, Codex or Cursor the same access.', plain_term(right, 'AI agent with Floor MCP', '<span>asks before it changes anything</span>', fs=13, foot_html=rfoot)))
    facts = ''.join(f'<span style="display:flex;align-items:center;gap:8px;color:{MUTED}">{ic(P["check"], 13, GREEN, 2.2)}{f}</span>' for f in
                    ['No open port on the device: it dials out to Floor', 'Every session and agent command is in the audit log', 'In the console: one Connect button on each device'])
    body = (f'<div style="display:flex;flex-direction:column;gap:8px"><span style="color:{INK};font-size:24px;font-weight:600;letter-spacing:-.025em">Floor Connect</span>'
            f'<span style="color:{MUTED};font-size:14px">Get into any of your devices, a Pi or an ESP32, without opening a port. Most of the time from your terminal or your AI agent.</span></div>'
            f'<div style="flex:1;min-height:0;display:flex;gap:20px">{cols}</div>'
            f'<div style="display:flex;gap:28px">{facts}</div>')
    return sheet('8A · How Connect is used: the CLI, and AI agents through Floor MCP', body)


# --- 8B · Device page: one Connect button ---------------------------------------------------------------------------------

def device_page():
    right = (f'<span style="position:relative;display:flex;align-items:center;gap:8px">{icon_btn("copy")}{connect_btn()}'
             + tip(f'Copy <span class="mono" style="color:{INK}">{CLI_CMD}</span>', right=56) + '</span>')
    head = dev_header('SL-GW-0141', 'Raspberry Pi 4', 'Gateway for 12 poles on Canal Road · floor-agent 0.3.1 · last seen now', right=right)
    stats = (stat('CPU', 'gauge', '12', '%', 'Load 0.4 over 15 min', pct=12)
             + stat('Memory', 'data', '412', 'MB', 'of 4 GB', pct=10)
             + stat('Disk', 'data', '18', 'GB', 'of 29 GB', pct=62)
             + stat('Poles on its mesh', 'fleet', '12', 'of 12', 'All answering', pct=100))
    vals = [212, 208, 190, 186, 180, 176, 182, 190, 230, 260, 248, 236, 228, 220, 214, 210, 205, 240, 420, 380, 260, 214, 196, 184]
    chart = panel('Mesh reply time', area(vals, 620, 262, 'r8mesh', limit=400) +
                  f'<div style="display:flex;justify-content:space-between;margin-top:8px;color:{FAINT};font-size:11.5px"><span>18:00</span><span>00:00</span><span>06:00</span><span>12:00</span><span>Now</span></div>',
                  desc='Median over the last 24 hours, in ms', right=seg(['24 h', '7 d'], '24 h'), pad='14px 20px 16px')
    acts = [('term', GREEN, 'Sara Khan opened a terminal', 'Console · 16 min · recorded', '17:05', True),
            ('spark', '#9aa4ff', 'Ahmed’s agent ran a command', 'Floor MCP · lightctl mesh route', '16:48', False),
            ('term', GREEN, 'Ahmed Raza opened a terminal', 'CLI · 26 min · recorded', '14:22', True),
            ('release', SOFT, 'lightd 2.4.0 installed', 'Release, ring 2', 'Yesterday', False),
            ('fleet', SOFT, 'Came online', 'After a power cut on feeder 4', 'Dec 5', False)]
    ah = ''
    for i, (icn, c, title, sub, when, rp) in enumerate(acts):
        icon_html = ic(P[icn], 13, c, 1.8, c if icn == 'spark' else 'none')
        ah += (f'<div style="display:flex;align-items:center;gap:12px;padding:10px 0;{"border-top:1px solid rgba(255,255,255,.04)" if i else ""}">'
               f'<span style="width:28px;height:28px;border-radius:8px;background:rgba(255,255,255,.04);display:flex;align-items:center;justify-content:center;flex-shrink:0">{icon_html}</span>'
               f'<div style="display:flex;flex-direction:column;gap:2px;min-width:0"><span style="color:{TEXT}">{title}</span><span style="color:{FAINT};font-size:12px">{sub}</span></div>'
               f'<span style="margin-left:auto;display:flex;align-items:center;gap:12px;flex-shrink:0">'
               + (f'<span style="display:flex;align-items:center;gap:5px;color:{MUTED};font-size:12px">{ic(P["play"], 10, MUTED, 1.8, MUTED)}Replay</span>' if rp else '')
               + f'<span class="n" style="color:{FAINT};font-size:12px;width:58px;text-align:right">{when}</span></span></div>')
    det = [('System', 'Debian 12 · arm64'), ('Address', '10.8.0.41 · LTE'), ('Location', 'Canal Road depot'), ('Claimed', 'Mar 3 by Sara Khan')]
    details = ('<div style="display:grid;grid-template-columns:repeat(4,1fr);gap:12px">' + ''.join(
        panel('', f'<div style="display:flex;flex-direction:column;gap:5px"><span style="color:{FAINT};font-size:12px">{k}</span><span style="color:{TEXT}">{v}</span></div>', pad='14px 18px') for k, v in det) + '</div>')
    act = panel('Activity', ah, right=f'<span style="color:{MUTED};font-size:12px">Audit log</span>', pad='2px 20px 6px')
    bd = f'''<div style="flex:1;min-height:0;padding:22px 24px 20px 28px;display:flex;flex-direction:column;gap:16px">
      {head}
      {utabs(DEV_TABS2, 'Overview')}
      <div style="display:grid;grid-template-columns:repeat(4,1fr);gap:12px">{stats}</div>
      <div style="display:grid;grid-template-columns:minmax(0,1fr) 440px;gap:12px;align-items:stretch">{chart}{act}</div>
      {details}
    </div>'''
    return board('8B · Device page: one Connect button', side('Devices'), pane(['Devices', 'SL-GW-0141'], bd, project=SL, lbl='Device'))


# --- 8C · Linux device: a plain terminal -------------------------------------------------------------------------------------

def linux_terminal():
    lines = [
        t(T_DIM, 'Connected to SL-GW-0141 in 0.8 s as pi. Recorded. Closes after 15 idle minutes.'),
        '',
        pprompt('systemctl status lightd --no-pager'),
        f'{t(T_GRN, "●")} lightd.service - Street light controller',
        f'     Loaded: loaded (/etc/systemd/system/lightd.service; {t(T_GRN, "enabled")})',
        f'     Active: {t(T_GRN, "active (running)", True)} since Thu 2026-12-11 17:05:14 PKT; 3min ago',
        '   Main PID: 812 (lightd)',
        '     Memory: 18.4M',
        '',
        pprompt('lightctl mesh route SL-PC-0217'),
        f'{t(T_DIM, "hop 1")}  SL-PC-0216   rssi -74',
        f'{t(T_DIM, "hop 2")}  SL-PC-0217   {t(T_RED, "no ack (3 tries)")}',
        pprompt('lightctl mesh reroute SL-PC-0217 --via SL-PC-0218'),
        f'route set, {t(T_GRN, "reply in 184 ms")}',
        '',
        pprompt('df -h /'),
        t(T_DIM, 'Filesystem      Size  Used Avail Use% Mounted on'),
        '/dev/mmcblk0p2   29G   18G   11G  62% /',
        '',
        pprompt('') + CURSOR,
    ]
    bd = f'''<div style="flex:1;min-height:0;padding:18px 24px 20px 24px;display:flex;flex-direction:column;gap:14px">
      {session_bar('SL-GW-0141', 'Raspberry Pi 4', cli_chip())}
      {plain_term(lines)}
    </div>'''
    return board('8C · Linux device: Connect opens a plain terminal', side('Devices'), pane(['Devices', 'SL-GW-0141', 'Terminal'], bd, project=SL, lbl='Terminal'))


# --- 8D · ESP32: its commands on top, its logs streaming under ------------------------------------------------------------------

def esp_console():
    g = lambda: t(T_GRN, '&gt;', True)  # noqa: E731
    cmds = [
        t(T_DIM, 'Connected to SL-PC-0215 through SL-GW-0141. Type help for the commands its firmware has.'),
        '',
        f'{g()} help',
        f'  {t(T_FG, "status")}             {t(T_DIM, "uptime, firmware, mesh link")}',
        f'  {t(T_FG, "dim")} {t(T_DIM, "&lt;0-100&gt;")}        {t(T_DIM, "set brightness now")}',
        f'  {t(T_FG, "relay")} {t(T_DIM, "&lt;n&gt; on|off")}   {t(T_DIM, "switch a relay")}',
        f'  {t(T_FG, "reboot")}             {t(T_DIM, "restart the board")}',
        f'{g()} status',
        '  up 3d 2h · firmware 2.4.1 · parent SL-PC-0216 · rssi -71 dBm',
        f'{g()} dim 40',
        f'  {t(T_GRN, "ok")}, brightness 40%',
        f'{g()} {CURSOR}',
    ]
    logs = log_lines([('17:01:58', 'I', 'mesh', 'parent SL-PC-0216, rssi -71 dBm'), ('17:02:03', 'D', 'relay', 'zero-cross ok, 50.02 Hz'),
                      ('17:02:09', 'W', 'mesh', 'parent lost, scanning 3 channels'), ('17:03:44', 'I', 'mesh', 'joined via SL-PC-0214, rssi -78 dBm'),
                      ('17:03:44', 'I', 'floor', 'link up, 14 queued readings sent'), ('17:04:52', 'I', 'dim', 'brightness 40%, by console (Sara Khan)'),
                      ('17:05:00', 'D', 'relay', 'zero-cross ok, 50.01 Hz'),
                      ('17:05:12', 'I', 'app', 'schedule: 40% until 05:30'), ('17:05:31', 'D', 'mesh', 'parent SL-PC-0214, rssi -77 dBm'), ('17:05:40', 'I', 'floor', '6 readings sent')])
    live = (f'<span style="display:flex;align-items:center;gap:6px"><span style="width:6px;height:6px;border-radius:99px;background:{T_GRN}"></span>Live</span>'
            f'{dchip("All", True)}{dchip("Warn")}{dchip("Error")}')
    bd = f'''<div style="flex:1;min-height:0;padding:18px 24px 20px 24px;display:flex;flex-direction:column;gap:14px">
      {session_bar('SL-PC-0215', 'ESP32-S3 · no shell, so you get its console', cli_chip('floor connect console sl/SL-PC-0215'))}
      <div style="flex:1;min-height:0;display:flex;flex-direction:column;gap:10px">
        {plain_term(cmds, 'Console', '<span>commands from firmware 2.4.1</span>', flex='1.25')}
        {plain_term(logs, 'Logs', live, flex='1', fs=12.5, pad='12px 18px')}
      </div>
    </div>'''
    return board('8D · ESP32: Connect opens its console, with its logs streaming under', side('Devices'), pane(['Devices', 'SL-PC-0215', 'Console'], bd, project=SL, lbl='Console'))


# --- 8E · Sessions are rows in the audit log, with a replay ------------------------------------------------------------------------

def audit_replay():
    rows = [('17:21', 'SK', 'Sara Khan', 'Terminal on SL-GW-0141', '16 min · ended by Sara', 'Console', 'Replay', True, ''),
            ('16:48', 'AR', 'Ahmed Raza', 'Agent ran lightctl mesh route', 'SL-GW-0141 · exit 1', 'MCP', 'Output', False, ''),
            ('16:30', 'ZN', 'Zara Naqvi', 'Terminal on SL-GW-0098 refused', 'Developers can’t open a terminal here', 'CLI', '', False, 'red'),
            ('15:12', 'AR', 'Ahmed Raza', 'Started rollout of lightd 2.4.1', 'Ring 2, 18 devices', 'Console', '', False, ''),
            ('14:48', 'AR', 'Ahmed Raza', 'Terminal on SL-GW-0098', '26 min · disk full on /var', 'CLI', 'Replay', False, ''),
            ('14:41', 'AR', 'Ahmed Raza', 'Downloaded /var/log/lightd.log', 'SL-GW-0098 · 2.1 MB', 'CLI', '', False, ''),
            ('11:05', 'SK', 'Sara Khan', 'Console on SL-PC-0215', '9 min · 4 commands', 'Console', 'Replay', False, ''),
            ('10:52', 'SK', 'Sara Khan', 'Changed the dimming schedule', 'All Canal Road poles', 'Console', '', False, ''),
            ('09:58', 'AR', 'Ahmed Raza', 'Agent read logs of SL-GW-0141', '200 lines · level warn', 'MCP', 'Output', False, ''),
            ('09:12', 'SK', 'Sara Khan', 'Invited Bilal Ahmed', 'As a developer', 'Console', '', False, '')]
    cols = 'grid-template-columns:48px 150px minmax(0,1fr) 66px 70px'
    body = (f'<div style="display:grid;{cols};gap:12px;align-items:center;height:36px;padding:0 18px;border-bottom:1px solid {LINE};color:{FAINT};font-size:12px">'
            + ''.join(f'<span>{h}</span>' for h in ['Time', 'Who', 'What', 'From', '']) + '</div>')
    for when, av, who, what, sub, frm, link, cur, tone in rows:
        lk = ''
        if link:
            lk = f'<span style="display:flex;align-items:center;gap:5px;justify-content:flex-end;color:{INK if cur else MUTED};font-size:12px">{ic(P["play"] if link == "Replay" else P["docs"], 10, INK if cur else MUTED, 1.8, (INK if cur else MUTED) if link == "Replay" else "none")}{link}</span>'
        body += (f'<div style="display:grid;{cols};gap:12px;align-items:center;height:54px;padding:0 18px;border-bottom:1px solid rgba(255,255,255,.04);{"background:rgba(255,255,255,.05);box-shadow:inset 2px 0 0 #4cc38a" if cur else ""}">'
                 f'<span class="n" style="color:{MUTED}">{when}</span><span style="display:flex;align-items:center;gap:9px;color:{TEXT};white-space:nowrap">{avatar(av, 22)}{who}</span>'
                 f'<div style="display:flex;flex-direction:column;gap:2px;min-width:0"><span style="color:{RED if tone == "red" else INK};white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{what}</span>'
                 f'<span style="color:{FAINT};font-size:12px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{sub}</span></div>'
                 f'<span style="color:{SOFT};font-size:12.5px">{frm}</span>{lk}</div>')
    table = f'<div style="border:1px solid {LINE};border-radius:12px;background:rgba(255,255,255,.018);box-shadow:0 1px 2px rgba(0,0,0,.25);overflow:hidden">{body}</div>'
    search = (f'<span style="height:30px;width:260px;display:inline-flex;align-items:center;gap:8px;padding:0 10px;border-radius:8px;border:1px solid rgba(255,255,255,.09);background:rgba(255,255,255,.025);color:{FAINT}">'
              f'{ic(P["search"], 13, FAINT, 2)}Search the audit log</span>')
    filt = (f'<div style="display:flex;align-items:center;gap:8px">{search}{sel("Who", "Anyone")}{sel("Kind", "Everything")}{sel("Range", "Today")}'
            f'<span style="margin-left:auto">{btn("Export CSV", icon="download")}</span></div>')
    rlines = [pprompt('systemctl status lightd --no-pager'), f'{t(T_GRN, "●")} lightd.service - Street light controller',
              f'     Active: {t(T_GRN, "active (running)", True)} since 17:05:14', '', pprompt('lightctl mesh route SL-PC-0217'),
              f'{t(T_DIM, "hop 1")}  SL-PC-0216   rssi -74', f'{t(T_DIM, "hop 2")}  SL-PC-0217   {t(T_RED, "no ack (3 tries)")}',
              pprompt('lightctl mesh reroute SL-PC-0217'), f'route set, {t(T_GRN, "reply in 184 ms")}', pprompt('') + CURSOR]
    ctrl = (f'<div style="flex-shrink:0;border-top:1px solid {T_LINE};background:{T_BAR};padding:10px 14px 12px;display:flex;flex-direction:column;gap:9px">'
            f'<div style="position:relative;height:4px;border-radius:99px;background:#24262b"><div style="width:58%;height:100%;border-radius:99px;background:{T_GRN}"></div>'
            f'<span style="position:absolute;left:calc(58% - 6px);top:-4px;width:12px;height:12px;border-radius:99px;background:#ffffff;box-shadow:0 1px 3px rgba(0,0,0,.5)"></span></div>'
            f'<div style="display:flex;align-items:center;gap:10px;font-size:12px;color:{T_DIM}">'
            f'<span style="width:28px;height:28px;border-radius:99px;background:{T_FG};display:flex;align-items:center;justify-content:center">{ic(P["pause"], 12, T_BG, 2.4)}</span>'
            f'<span class="mono" style="color:{T_FG}">9:12 / 16:03</span><span style="margin-left:auto;display:flex;gap:2px">{dchip("1×")}{dchip("2×", True)}{dchip("4×")}</span></div></div>')
    rterm = plain_term(rlines, 'Replay', '<span>SL-GW-0141</span>', fs=11.5, pad='12px 14px', foot_html=ctrl)
    meta = kv([('Who', 'Sara Khan, Owner'), ('From', 'Console, Lahore'), ('When', 'Today 17:05 to 17:21'), ('Kept until', 'Jan 10')])
    rail = (f'<div style="width:420px;flex-shrink:0;border:1px solid {LINE};border-radius:12px;background:rgba(255,255,255,.018);box-shadow:0 1px 2px rgba(0,0,0,.25);display:flex;flex-direction:column;overflow:hidden">'
            f'<div style="display:flex;align-items:center;gap:10px;padding:16px 18px 12px"><div style="display:flex;flex-direction:column;gap:3px"><span style="color:{INK};font-weight:600;font-size:14px">Terminal on SL-GW-0141</span>'
            f'<span style="color:{MUTED};font-size:12.5px">16 min · ended by Sara</span></div><span style="margin-left:auto;display:flex">{icon_btn("close", 28)}</span></div>'
            f'<div style="height:330px;display:flex;padding:0 14px">{rterm}</div><div style="padding:6px 18px 4px">{meta}</div></div>')
    head = page_title('Audit log', 'Every change in Street Lights, every Connect session, and everything Floor refused.')
    bd = f'''<div style="flex:1;min-height:0;padding:22px 24px 20px 28px;display:flex;flex-direction:column;gap:16px">
      {head}
      {filt}
      <div style="flex:1;min-height:0;display:flex;gap:14px;align-items:flex-start"><div style="flex:1;min-width:0">{table}</div>{rail}</div>
    </div>'''
    return board('8E · Sessions are rows in the audit log, with a replay', side('Watch'), pane(['Watch', 'Audit log'], bd, project=SL, lbl='Audit log'))


# --- 8F · States: the button, and the terminal -------------------------------------------------------------------------------------

def states_simple():
    btns = [(connect_btn(), 'Ready', 'Opens a terminal, or the console on a microcontroller.'),
            (connect_btn('Connecting', busy=True), 'Connecting', 'Floor calls the device. It answers in about a second.'),
            (connect_btn(dim=True), 'Offline', 'Last seen 2 h ago. Try again when it’s back.'),
            (connect_btn(dim=True), 'Old agent', 'Runs floor-agent 0.1.4. Connect needs 0.2 or later.'),
            (connect_btn(dim=True), 'Turned off', 'Connect is off in this device’s own settings.'),
            (connect_btn(dim=True), 'Not allowed', 'Only owners can open a terminal in Street Lights.')]
    bh = ''.join(f'<div style="border:1px solid {LINE};border-radius:12px;background:rgba(255,255,255,.018);padding:22px 18px 18px;display:flex;flex-direction:column;gap:14px">'
                 f'<div style="height:40px;display:flex;align-items:center">{b}</div><div style="display:flex;flex-direction:column;gap:4px">'
                 f'<span style="color:{INK};font-weight:500">{n}</span><span style="color:{MUTED};font-size:12.5px;line-height:1.45">{d}</span></div></div>' for b, n, d in btns)

    def dbtn(label, primary=False):
        st = f'background:{T_GRN};color:{T_BG};font-weight:500' if primary else f'border:1px solid #2c2f34;color:{T_FG}'
        return f'<span style="height:30px;display:inline-flex;align-items:center;padding:0 14px;border-radius:99px;font-size:12.5px;{st}">{label}</span>'

    def tcell(title, inner):
        return (f'<div style="display:flex;flex-direction:column;gap:10px;min-width:0"><span style="color:{INK};font-weight:500">{title}</span>'
                f'<div style="height:440px;display:flex;flex-direction:column;border-radius:12px;overflow:hidden;background:{T_BG};border:1px solid {T_LINE}">'
                f'{dark_head("SL-GW-0141", "")}{inner}</div></div>')

    def centre(icon_html, title, desc, actions):
        return (f'<div style="flex:1;display:flex;flex-direction:column;align-items:center;justify-content:center;text-align:center;gap:10px;padding:0 26px">'
                f'{icon_html}<span style="color:{T_FG};font-size:14px;font-weight:600;margin-top:4px">{title}</span>'
                f'<span style="color:{T_DIM};font-size:12.5px;line-height:1.5">{desc}</span><div style="display:flex;gap:8px;margin-top:6px">{actions}</div></div>')
    icn = lambda name, c: f'<span style="width:40px;height:40px;border-radius:12px;background:#17191c;border:1px solid {T_LINE};display:flex;align-items:center;justify-content:center">{ic(P[name], 18, c, 1.8)}</span>'  # noqa: E731
    ended_lines = [t('#3b3f45', s) for s in ['pi@sl-gw-0141:~ $ df -h /', '/dev/mmcblk0p2  29G  18G  62% /', 'pi@sl-gw-0141:~ $ uptime', ' 17:21  up 6 days,  load 0.40', 'pi@sl-gw-0141:~ $']]
    ended = (f'<div class="mono" style="flex:1;padding:14px 16px;font-size:12px;line-height:1.7;white-space:pre">{"<br>".join(ended_lines)}</div>'
             f'<div style="flex-shrink:0;border-top:1px solid {T_LINE};background:{T_BAR};padding:12px 14px;display:flex;align-items:center;gap:10px">'
             f'<span style="color:{T_FG};font-size:12.5px;line-height:1.4">Ended after 15 idle minutes.<br><span style="color:{T_DIM}">It was recorded.</span></span><span style="margin-left:auto">{dbtn("Reconnect", True)}</span></div>')
    terms = (tcell('Calling the device', centre(f'<span style="width:40px;height:40px;display:flex;align-items:center;justify-content:center">{spinner(26, T_GRN, 2.2)}</span>',
                                                'Connecting to SL-GW-0141', 'Usually under a second. If it doesn’t answer in 20 s, you’ll see why.', dbtn('Cancel')))
             + tcell('Passkey needed', centre(icn('key', T_GRN), 'Confirm it’s you', 'A terminal needs a passkey from the last 15 minutes.', dbtn('Use passkey', True) + dbtn('Cancel')))
             + tcell('No answer', centre(icn('clock', T_AMB), 'SL-GW-0141 didn’t answer', 'It’s online, but its agent didn’t pick up in 20 s.', dbtn('Try again', True) + dbtn('Its logs')))
             + tcell('Ended', ended))
    lbl = lambda s: f'<span style="color:{FAINT};font-size:12px;font-weight:500;letter-spacing:.02em;text-transform:uppercase">{s}</span>'  # noqa: E731
    body = (f'<div style="display:flex;flex-direction:column;gap:8px"><span style="color:{INK};font-size:22px;font-weight:600;letter-spacing:-.02em">Connect states</span>'
            f'<span style="color:{MUTED}">One reason, one next step. The button is greyed when the device can’t take a session, and says why.</span></div>'
            f'{lbl("The Connect button")}<div style="display:grid;grid-template-columns:repeat(6,1fr);gap:12px">{bh}</div>'
            f'{lbl("In the terminal")}<div style="display:grid;grid-template-columns:repeat(4,1fr);gap:14px">{terms}</div>')
    return sheet('8F · Connect states: the button and the terminal', body)


BOARDS = {
    'R8-How': how_it_works, 'R8-Device': device_page, 'R8-Terminal': linux_terminal, 'R8-Console': esp_console,
    'R8-Audit': audit_replay, 'R8-States': states_simple,
}


if __name__ == '__main__':
    only = sys.argv[1:]
    for name, fn in BOARDS.items():
        if only and name not in only:
            continue
        html = fn()
        open(os.path.join(OUT, name + '.dc.html'), 'w').write(forest(html))
        open(os.path.join(OUT, name + '-Light.dc.html'), 'w').write(light(html).replace('<title>8', '<title>Light · 8'))
    print('ok')
