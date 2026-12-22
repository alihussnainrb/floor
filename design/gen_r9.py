"""Round 9: feedback. Report a bug, request a feature, follow what happened to it."""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gen_r6  # noqa: E402
import gen_r8  # noqa: E402
from gen_r4 import FAINT, GREEN, INK, LINE, MUTED, OUT, P, SEARCH, SOFT, TEXT, AMBER, forest, ic, light, nav_row, head, tail  # noqa: E402
from gen_r5 import TEAM, board, popover, SEP  # noqa: E402
from gen_r6 import (  # noqa: E402
    RED, avatar, badge, btn, chip, env_card, icon_tile, kv, page_title, panel, seg, toggle, utabs, plain_pane, halo, team_head,
)
from gen_r8 import sel, T_BG, T_LINE, T_FG, T_DIM, T_RED, T_AMB, t  # noqa: E402

P.update({
    'bug': 'M8.5 9.5a3.5 3.5 0 0 1 7 0V15a3.5 3.5 0 0 1-7 0zM12 10v8.5M4 13h4.5M15.5 13H20M5 7.5l3.5 2.2M19 7.5l-3.5 2.2M5 19l3.5-2M19 19l-3.5-2',
    'idea': 'M9 18h6M10 21h4M12 3a6 6 0 0 0-3.5 10.9c.6.4 1 1.1 1 1.8V16h5v-.3c0-.7.4-1.4 1-1.8A6 6 0 0 0 12 3z',
    'question': 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM9.5 9.2a2.5 2.5 0 1 1 3.5 2.3c-.6.3-1 .9-1 1.6v.4M12 16.8h.01',
    'image': 'M4 5h16v14H4zM4 15l4-4 4 4 3-3 5 5M15 9h.01',
    'pen': 'M4 20l4-1L19 8l-3-3L5 16zM14 7l3 3',
    'vote': 'M12 19V6M6 11.5 12 5.5l6 6',
    'send': 'M4 12 20 4l-6 16-3-7z',
    'git': 'M6 3v12M18 9a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM6 21a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM18 9a9 9 0 0 1-9 9',
    'merge': 'M6 3v18M6 9c0 4 4 6 12 6M15 12l3 3-3 3',
    'inbox': 'M3 13l3-8h12l3 8v6H3zM3 13h5l1 3h6l1-3h5',
    'bell': 'M6 16v-5a6 6 0 0 1 12 0v5l2 2H4zM10 20.5h4',
    'clock': 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 7v5l3 2',
    'cloud-off': 'M3 3l18 18M8 8a6 6 0 0 1 11 4 4 4 0 0 1 0 6M16 18H7a5 5 0 0 1-1.5-9.8',
})

FB_ACTIVE = [False]


def foot_fb(env_html):
    on = FB_ACTIVE[0]
    fb = (f'<a href="#" style="height:30px;display:flex;align-items:center;gap:10px;padding:0 8px;margin:0 4px;border-radius:7px;'
          f'{"background:rgba(255,255,255,.06);color:" + INK + ";font-weight:500" if on else "color:" + MUTED}">{ic(P["bug"], 15, GREEN if on else MUTED)}Feedback'
          f'<span style="margin-left:auto;display:flex;gap:3px"><span class="k">⌘</span><span class="k">.</span></span></a>')
    return f'''<div style="margin-top:auto;display:flex;flex-direction:column;gap:1px">
      <a href="#" style="height:30px;display:flex;align-items:center;gap:10px;padding:0 8px;margin:0 4px;border-radius:7px;color:#d0d3d8">{ic(P['spark'], 15, fill='#9aa4ff')}Ask Floor<span style="margin-left:auto;display:flex;gap:3px"><span class="k">⌘</span><span class="k">J</span></span></a>
      {fb}
      <a href="#" style="height:30px;display:flex;align-items:center;gap:10px;padding:0 8px;margin:0 4px;border-radius:7px;color:{MUTED}">{ic(P['docs'], 15, MUTED)}Docs</a>
      {env_html}
      <div style="height:36px;display:flex;align-items:center;gap:9px;padding:0 8px;margin:0 4px"><span style="width:22px;height:22px;border-radius:99px;background:#2b2d31;color:{TEXT};font-size:9.5px;font-weight:600;display:flex;align-items:center;justify-content:center">SK</span><span style="color:{SOFT}">Sara Khan</span></div>
    </div>'''


gen_r6.foot = foot_fb
gen_r8.foot = foot_fb

KIND = {'Bug': ('bug', '#f07178'), 'Idea': ('idea', '#e9b45a'), 'Question': ('question', '#9aa4ff')}
STATUS = {'New': 'grey', 'Looking into it': 'violet', 'Planned': 'violet', 'In progress': 'amber', 'Fixed': 'green', 'Shipped': 'green',
          'Under review': 'grey', 'Need more info': 'amber', "Won't do": 'grey', 'Merged': 'grey'}


def field(lbl, inner, hint='', h=36, focus=False, mono=False):
    st = 'border:1px solid rgba(76,195,138,.45);box-shadow:0 0 0 3px rgba(76,195,138,.1)' if focus else 'border:1px solid rgba(255,255,255,.09)'
    hh = f'height:{h}px;line-height:{h - 2}px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis' if h <= 40 else f'min-height:{h}px;padding-top:9px;padding-bottom:9px;line-height:1.55'
    hint_html = f'<span style="color:{FAINT};font-weight:400"> · {hint}</span>' if hint else ''
    return (f'<div style="display:flex;flex-direction:column;gap:6px"><span style="color:{MUTED};font-size:12px">{lbl}{hint_html}</span>'
            f'<div class="{"mono" if mono else ""}" style="{hh};display:block;box-sizing:border-box;padding-left:12px;padding-right:12px;border-radius:8px;{st};background:rgba(255,255,255,.025);color:{TEXT}">{inner}</div></div>')


CARET = f'<span style="display:inline-block;width:1.5px;height:15px;background:{INK};margin-left:1px;vertical-align:-3px"></span>'


def mini_shot(w=168, h=100, mark=True):
    """A tiny picture of the page the person was on, with their red box drawn on it."""
    rows = ''.join(f'<div style="display:flex;gap:4px;align-items:center;height:9px"><span style="width:9px;height:6px;border-radius:2px;background:rgba(255,255,255,.12)"></span>'
                   f'<span style="flex:1;height:4px;border-radius:2px;background:rgba(255,255,255,.08)"></span><span style="width:16px;height:5px;border-radius:99px;background:{c}"></span></div>'
                   for c in ['rgba(76,195,138,.5)', 'rgba(76,195,138,.5)', 'rgba(229,72,77,.6)', 'rgba(76,195,138,.5)', 'rgba(255,255,255,.12)'])
    box = (f'<span style="position:absolute;left:{w * .52:.0f}px;top:{h * .5:.0f}px;width:{w * .4:.0f}px;height:{h * .2:.0f}px;border:1.5px solid {RED};border-radius:3px"></span>') if mark else ''
    return (f'<div style="position:relative;width:{w}px;height:{h}px;flex-shrink:0;border-radius:8px;overflow:hidden;border:1px solid rgba(255,255,255,.1);background:#0d0e10;display:flex">'
            f'<div style="width:{w * .2:.0f}px;background:#0a0b0c;border-right:1px solid rgba(255,255,255,.06)"></div>'
            f'<div style="flex:1;padding:{h * .12:.0f}px 8px;display:flex;flex-direction:column;gap:{h * .045:.0f}px">{rows}</div>{box}</div>')


def ctx_row(icon, title, sub, on=True, extra=''):
    return (f'<div style="display:flex;align-items:flex-start;gap:12px;padding:10px 0;border-top:1px solid rgba(255,255,255,.04)">'
            f'<span style="padding-top:2px;display:flex">{ic(P[icon], 14, MUTED if on else "#3a3d43")}</span><div style="display:flex;flex-direction:column;gap:2px;min-width:0;flex:1"><span style="color:{TEXT if on else FAINT}">{title}</span>'
            f'<span style="color:{FAINT};font-size:12px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{sub}</span>{extra}</div><span style="padding-top:4px;display:flex">{toggle(on)}</span></div>')


def kind_seg(cur):
    out = ''
    for k, (i, c) in KIND.items():
        on = k == cur
        out += (f'<span style="flex:1;height:32px;display:flex;align-items:center;justify-content:center;gap:7px;border-radius:7px;white-space:nowrap;'
                f'{"background:rgba(255,255,255,.09);color:" + INK + ";font-weight:500;box-shadow:0 1px 2px rgba(0,0,0,.25)" if on else "color:" + MUTED}">{ic(P[i], 14, c if on else FAINT)}{k}</span>')
    return f'<div style="display:flex;padding:3px;border-radius:10px;border:1px solid rgba(255,255,255,.08);background:rgba(255,255,255,.02)">{out}</div>'


# --- 9A · Quick feedback from anywhere --------------------------------------------------------------------------------------

def quick():
    FB_ACTIVE[0] = True
    base = gen_r8.devices()
    FB_ACTIVE[0] = False
    inner = f'''<div style="padding:10px 10px 4px;display:flex;flex-direction:column;gap:12px">
        <div style="display:flex;align-items:center;gap:8px"><span style="color:{INK};font-weight:600;font-size:14px">Send feedback</span><span style="margin-left:auto" class="k">esc</span></div>
        {kind_seg('Bug')}
        <div style="min-height:96px;box-sizing:border-box;padding:10px 12px;border-radius:9px;border:1px solid rgba(76,195,138,.45);box-shadow:0 0 0 3px rgba(76,195,138,.1);background:rgba(255,255,255,.025);color:{TEXT};line-height:1.55">
          The Connect column says SL-GW-0077 needs agent 0.2, but it already runs 0.2.1 since this morning.{CARET}</div>
        <div style="display:flex;flex-direction:column">
          <span style="color:{FAINT};font-size:12px;padding-bottom:2px">Sent with it</span>
          <div style="display:flex;align-items:center;gap:12px;padding:10px 0;border-top:1px solid rgba(255,255,255,.04)">{mini_shot(92, 56)}
            <div style="display:flex;flex-direction:column;gap:3px;flex:1;min-width:0"><span style="color:{TEXT}">Screenshot of this page</span><span style="color:{FAINT};font-size:12px">You drew 1 box · Edit</span></div>{toggle(True)}</div>
          {ctx_row('link', 'Where you were', 'Street Lights › Devices')}
          {ctx_row('code', 'Console errors and requests', '1 error, last 5 requests with their ids')}
        </div>
      </div>
      <div style="height:48px;display:flex;align-items:center;gap:10px;padding:0 10px;margin:6px -6px -6px;border-top:1px solid {LINE};background:rgba(255,255,255,.015);border-radius:0 0 12px 12px">
        <span style="color:{FAINT};font-size:12px">Replies come back here and by email</span>
        <span style="margin-left:auto;display:flex;gap:6px;align-items:center">{btn("More detail")}{btn("Send", True, "send")}</span></div>'''
    ov = (f'<div style="position:absolute;inset:0;background:rgba(4,5,6,.35);z-index:4"></div>' + popover(250, 296, 410, inner)
          + f'<div style="position:absolute;left:236px;top:752px;width:14px;height:1px"></div>')
    return base.replace('8K · Devices list: a Connect column', '9A · Feedback from anywhere: ⌘. or the sidebar').replace('\n</div>\n</x-dc>', ov + '\n</div>\n</x-dc>', 1)


# --- 9B · A full bug report -----------------------------------------------------------------------------------------------------

def bug_report():
    FB_ACTIVE[0] = True
    sidebar = gen_r6.team_side('')
    FB_ACTIVE[0] = False
    shot = f'''<div style="position:relative;height:250px;border-radius:10px;overflow:hidden;border:1px solid rgba(255,255,255,.1);background:#0d0e10;display:flex">
        <div style="width:110px;background:#0a0b0c;border-right:1px solid rgba(255,255,255,.06);padding:14px 10px;display:flex;flex-direction:column;gap:9px">{''.join('<span style="height:6px;border-radius:3px;background:rgba(255,255,255,' + a + ')"></span>' for a in ['.14', '.08', '.08', '.08', '.14', '.08', '.08'])}</div>
        <div style="flex:1;padding:18px 18px;display:flex;flex-direction:column;gap:9px">
          <span style="width:120px;height:9px;border-radius:3px;background:rgba(255,255,255,.2)"></span><span style="width:200px;height:6px;border-radius:3px;background:rgba(255,255,255,.08);margin-bottom:6px"></span>
          {''.join(f'<div style="display:flex;align-items:center;gap:10px;height:20px;border-bottom:1px solid rgba(255,255,255,.04)"><span style="width:70px;height:6px;border-radius:3px;background:rgba(255,255,255,.14)"></span><span style="width:60px;height:5px;border-radius:3px;background:rgba(255,255,255,.07)"></span><span style="flex:1"></span><span style="width:{w}px;height:6px;border-radius:3px;background:{c}"></span></div>' for w, c in [(70, 'rgba(76,195,138,.45)'), (70, 'rgba(76,195,138,.45)'), (60, 'rgba(76,195,138,.45)'), (96, 'rgba(255,255,255,.14)'), (70, 'rgba(76,195,138,.45)'), (90, 'rgba(255,255,255,.14)')])}
        </div>
        <span style="position:absolute;right:16px;top:139px;width:150px;height:26px;border:2px solid {RED};border-radius:5px"></span>
        <span style="position:absolute;right:30px;top:172px;padding:4px 8px;border-radius:6px;background:{RED};color:#ffffff;font-size:11.5px;font-weight:500">Already on 0.2.1</span>
        <div style="position:absolute;left:50%;transform:translateX(-50%);bottom:10px;display:flex;gap:2px;padding:3px;border-radius:9px;background:#17181a;border:1px solid rgba(255,255,255,.1);box-shadow:0 8px 20px -6px rgba(0,0,0,.6)">
          {''.join(f'<span style="width:28px;height:26px;border-radius:6px;display:flex;align-items:center;justify-content:center;{"background:rgba(255,255,255,.09)" if i == 0 else ""}">{ic(P[n], 13, SOFT if i else "#ffffff", 1.8)}</span>' for i, n in enumerate(['pen', 'image', 'close']))}
          <span style="width:1px;background:rgba(255,255,255,.08);margin:3px 2px"></span><span style="width:26px;height:26px;display:flex;align-items:center;justify-content:center"><span style="width:12px;height:12px;border-radius:99px;background:{RED}"></span></span>
          <span style="height:26px;display:flex;align-items:center;padding:0 8px;color:{SOFT};font-size:12px">Hide private bits</span></div>
      </div>'''
    form = panel('', f'''<div style="display:flex;flex-direction:column;gap:14px">
        {kind_seg('Bug')}
        {field('Title', 'Connect column says “needs agent 0.2” on a device running 0.2.1')}
        {field('What happened', 'SL-GW-0077 was updated to floor-agent 0.2.1 this morning with release r-118. The devices list still shows Connect as Off · Needs agent 0.2, and opening a shell fails with no_answer.' + CARET, h=92, focus=True)}
        <div style="display:grid;grid-template-columns:1fr 1fr;gap:12px">{field('What you expected', 'Connect: Available', h=36)}{field('How often', 'Every time, on 1 device', h=36)}</div>
        <div style="display:flex;flex-direction:column;gap:6px"><span style="color:{MUTED};font-size:12px">Screenshot <span style="color:{FAINT}">· draw on it, or blur anything private</span></span>{shot}</div>
      </div>''', pad='18px 20px 20px')
    errs = [f'{t(T_RED, "TypeError")} “version” of undefined', f'{t(T_DIM, "  at connectCell (devices.tsx:212)")}']
    reqs = [('GET', '/v1/projects/sl/devices', '200', '88 ms', 'req_7Hq2'), ('GET', '/v1/projects/sl/devices/SL-GW-0077/connect', '500', '1.2 s', 'req_7Hq9'),
            ('POST', '/v1/projects/sl/devices/SL-GW-0077/connect/sessions', '504', '20 s', 'req_7HqA')]
    rq = ''.join(f'<div class="mono" style="display:flex;align-items:center;gap:8px;height:22px;font-size:11.5px"><span style="color:{FAINT};width:34px">{m}</span>'
                 f'<span style="color:{SOFT};white-space:nowrap;overflow:hidden;text-overflow:ellipsis;flex:1;min-width:0">{p}</span><span style="color:{RED if c.startswith("5") else GREEN}">{c}</span></div>' for m, p, c, d, i in reqs)
    errbox = f'<div class="mono" style="overflow:hidden;margin-top:8px;padding:8px 10px;border-radius:7px;background:{T_BG};border:1px solid {T_LINE};font-size:11.5px;line-height:1.6;color:{T_FG};white-space:pre">{"<br>".join(errs)}</div>'
    send = panel('What Floor gets', ctx_row('link', 'Where you were', 'Street Lights › Devices, device SL-GW-0077')
                 + ctx_row('code', 'Console errors', '1 error in the last 10 minutes', extra=errbox)
                 + ctx_row('globe', 'Last requests', 'With request ids, so we can find the server logs', extra=f'<div style="margin-top:6px">{rq}</div>')
                 + ctx_row('server', 'Versions', 'console 0.9.3 · floord 0.14.1 · Chrome 131, macOS'),
                 desc='Nothing from your devices: no telemetry, logs, keys or variables.', pad='0 20px 6px')
    who = panel('', kv([('Visible to', 'You, team owners, Floor support'), ('Replies', 'Here and by email')]), pad='4px 20px 6px')
    head_html = page_title('Report a bug', 'The more we can reproduce, the faster it’s fixed. Fields you skip are fine.')
    body = f'''<div style="flex:1;min-height:0;padding:22px 24px 20px 28px;display:flex;flex-direction:column;gap:16px">
      {head_html}
      <div style="flex:1;min-height:0;display:grid;grid-template-columns:minmax(0,1fr) 380px;gap:14px;align-items:start">{form}
        <div style="display:flex;flex-direction:column;gap:12px">{send}{who}
          <div style="display:flex;gap:8px;justify-content:flex-end">{btn("Save draft")}{btn("Send report", True, "send")}</div></div>
      </div>
    </div>'''
    return board('9B · Report a bug: screenshot to draw on, and the context that helps', sidebar, plain_pane(['Feedback', 'Report a bug'], body, lbl='Report'))


# --- 9C · Feature requests: vote, or ask for something new --------------------------------------------------------------------

def requests():
    FB_ACTIVE[0] = True
    sidebar = gen_r6.team_side('')
    FB_ACTIVE[0] = False
    sim = [('Reboot many devices at once', 'Planned', 64, True), ('Run a command on a whole label', 'Under review', 31, False), ('Schedule a reboot window', 'Under review', 12, False)]
    sh = ''.join(f'<div style="display:flex;align-items:center;gap:12px;padding:10px 0;{"border-top:1px solid rgba(255,255,255,.04)" if i else ""}">'
                 f'<div style="display:flex;flex-direction:column;gap:3px;min-width:0;flex:1"><span style="color:{INK}">{n}</span><span style="display:flex;gap:8px;align-items:center">{badge(s, STATUS[s], False)}<span class="n" style="color:{FAINT};font-size:12px">{v} votes</span></span></div>'
                 f'{btn("Voted" if mine else "Vote", mine, "vote")}</div>' for i, (n, s, v, mine) in enumerate(sim))
    compose = panel('Ask for something', f'''<div style="display:flex;flex-direction:column;gap:12px">
        {field('What would help', 'Reboot all gateways on Canal Road at once' + CARET, focus=True)}
        <div style="border-radius:10px;border:1px solid {LINE};background:rgba(255,255,255,.02);padding:4px 14px 6px">
          <div style="display:flex;align-items:center;gap:8px;padding:8px 0 2px;color:{MUTED};font-size:12px">{ic(P["search"], 12, FAINT, 2)}3 requests sound like this. Vote on one instead?</div>{sh}</div>
        {field('Why it matters to you', 'After a firmware push we reboot 40 gateways by hand, one at a time.', h=64)}
      </div>''', pad='12px 20px 16px', foot=f'<span style="color:{FAINT};font-size:12px">Other teams see the title, not who asked</span><span style="margin-left:auto">{btn("Post request", True)}</span>')
    reqs = [('Reboot many devices at once', 'Planned', 64, 'Fleet', True, 'Q1'), ('Webhooks for Connect sessions', 'In progress', 41, 'Connect', True, ''),
            ('Map tiles that work offline', 'Under review', 38, 'Devices', False, ''), ('Postgres read replicas', 'Under review', 27, 'Data', False, ''),
            ('Dark mode for the docs', 'Shipped', 22, 'Docs', True, 'Dec 4'), ('Per-device API keys with expiry', 'Planned', 19, 'Auth', False, 'Q1'),
            ('Device groups with their own config', 'Under review', 17, 'Fleet', False, ''), ('Terraform provider', 'Under review', 14, 'Deploys', False, ''),
            ('Grafana data source', "Won't do", 9, 'Watch', False, '')]
    rh = ''.join(f'<div style="display:flex;align-items:center;gap:14px;height:56px;{"border-top:1px solid rgba(255,255,255,.04)" if i else ""}">'
                 f'<span style="width:48px;height:44px;flex-shrink:0;border-radius:9px;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:1px;'
                 f'{"background:rgba(76,195,138,.1);border:1px solid rgba(76,195,138,.35)" if mine else "border:1px solid rgba(255,255,255,.08)"}">{ic(P["vote"], 12, GREEN if mine else MUTED, 2.2)}'
                 f'<span class="n" style="color:{INK if mine else SOFT};font-size:12.5px;font-weight:600">{v}</span></span>'
                 f'<div style="display:flex;flex-direction:column;gap:3px;min-width:0;flex:1"><span style="color:{INK}">{n}</span><span style="color:{FAINT};font-size:12px">{area}</span></div>'
                 f'<span style="display:flex;align-items:center;gap:8px">{"<span style=color:#62666d;font-size:12px>" + when + "</span>" if when else ""}{badge(s, STATUS[s], False)}</span></div>'
                 for i, (n, s, v, area, mine, when) in enumerate(reqs))
    lst = panel('', utabs([('Top', ''), ('New', ''), ('Planned', '6'), ('Shipped', '23')], 'Top') + f'<div style="padding-top:4px">{rh}</div>', pad='6px 20px 6px')
    head_html = page_title('Feature requests', 'Vote for what you need. Floor builds the top of this list first, and tells you when it ships.', seg(['All areas', 'Fleet', 'Connect', 'Data'], 'All areas'))
    body = f'''<div style="flex:1;min-height:0;padding:22px 24px 20px 28px;display:flex;flex-direction:column;gap:16px">
      {head_html}
      <div style="flex:1;min-height:0;display:grid;grid-template-columns:minmax(0,1fr) 420px;gap:14px;align-items:start">{lst}{compose}</div>
    </div>'''
    return board('9C · Feature requests: vote, or ask for something new', sidebar, plain_pane(['Feedback', 'Feature requests'], body, lbl='Requests'))


# --- 9D · Your reports and what happened to them ------------------------------------------------------------------------------

def mine():
    FB_ACTIVE[0] = True
    sidebar = gen_r6.team_side('')
    FB_ACTIVE[0] = False
    items = [('Bug', 'Connect column says “needs agent 0.2”', 'Fixed', 'Floor replied · 2 h ago', True, True),
             ('Idea', 'Reboot many devices at once', 'Planned', '64 votes · Q1', False, False),
             ('Bug', 'Map stays blank on Firefox', 'Need more info', 'Floor asked a question', False, True),
             ('Question', 'Can one device belong to two projects?', 'Fixed', 'Answered Dec 9', False, False),
             ('Bug', 'Usage chart shows yesterday twice', 'Looking into it', 'Reproduced Dec 8', False, False),
             ('Idea', 'Export the audit log as CSV', 'Shipped', 'In floord 0.13 · Nov 28', False, False)]
    lh = ''
    for k, title, st, sub, cur, unread in items:
        i, c = KIND[k]
        lh += (f'<div style="display:flex;align-items:center;gap:12px;height:62px;padding:0 14px;border-bottom:1px solid rgba(255,255,255,.04);{"background:rgba(255,255,255,.05)" if cur else ""}">'
               f'{icon_tile(i, c, 28)}<div style="display:flex;flex-direction:column;gap:3px;min-width:0;flex:1"><span style="color:{INK};white-space:nowrap;overflow:hidden;text-overflow:ellipsis;{"font-weight:500" if unread else ""}">{title}</span>'
               f'<span style="color:{FAINT};font-size:12px">{sub}</span></div><span style="display:flex;flex-direction:column;align-items:flex-end;gap:6px">{badge(st, STATUS[st], False)}'
               f'{"<span style=width:7px;height:7px;border-radius:99px;background:#4cc38a></span>" if unread else ""}</span></div>')
    lst = (f'<section style="width:400px;flex-shrink:0;border-radius:12px;background:#101112;border:1px solid {LINE};display:flex;flex-direction:column;overflow:hidden">'
           f'<div style="height:52px;display:flex;align-items:center;gap:8px;padding:0 14px;border-bottom:1px solid rgba(255,255,255,.05)"><span style="color:{INK};font-weight:500">Your feedback</span>'
           f'<span style="margin-left:auto;display:flex;gap:6px">{btn("New", True, "plus")}</span></div>'
           f'<div style="height:44px;display:flex;align-items:center;gap:6px;padding:0 12px;border-bottom:1px solid rgba(255,255,255,.05)">{seg(["Open", "Closed", "Team"], "Open")}</div>{lh}</section>')
    steps = [('Received', 'Dec 11 09:12', True), ('Reproduced', '09:40, on floord 0.14.1', True), ('Fixed', 'floord 0.14.2, 11:05', True), ('On your server', 'When you update', False)]
    tl = ''.join(f'<div style="flex:1;display:flex;flex-direction:column;gap:8px"><div style="display:flex;align-items:center;gap:0">'
                 f'<span style="width:18px;height:18px;border-radius:99px;flex-shrink:0;display:flex;align-items:center;justify-content:center;{"background:" + GREEN if done else "border:1.5px solid rgba(255,255,255,.2)"}">{ic(P["check"], 11, "#04140b", 2.6) if done else ""}</span>'
                 + (f'<span style="flex:1;height:2px;background:{GREEN if steps[j + 1][2] else "rgba(255,255,255,.1)"}"></span>' if j < len(steps) - 1 else '') +
                 f'</div><span style="color:{INK if done else MUTED};font-weight:500">{s}</span><span style="color:{FAINT};font-size:12px">{d}</span></div>' for j, (s, d, done) in enumerate(steps))

    def msg(av, name, role, when, body, floor=False):
        a = (f'<span style="width:28px;height:28px;border-radius:99px;flex-shrink:0;background:#16301f;display:flex;align-items:center;justify-content:center">{gen_r5_mark()}</span>' if floor else avatar(av, 28))
        return (f'<div style="display:flex;gap:12px"><span>{a}</span><div style="display:flex;flex-direction:column;gap:5px;min-width:0"><span style="display:flex;gap:8px;align-items:baseline">'
                f'<span style="color:{INK};font-weight:500">{name}</span><span style="color:{FAINT};font-size:12px">{role} · {when}</span></span><span style="color:{TEXT};line-height:1.55">{body}</span></div></div>')
    sent = (f'<div style="display:flex;gap:6px;margin-top:4px;flex-wrap:wrap">{chip("Screenshot, 1 box")}{chip("1 console error")}{chip("3 requests")}{chip("floord 0.14.1")}</div>')
    thread = (msg('SK', 'Sara Khan', 'You', '09:12', 'SL-GW-0077 was updated to floor-agent 0.2.1 this morning. The devices list still says Connect needs 0.2, and a shell fails with no_answer.' + sent)
              + msg('', 'Mehwish at Floor', 'Floor support', '09:40', 'Thanks, reproduced from your request ids. The list read the agent version from the claim, not from the device’s latest hello, so it went stale after an update.', True)
              + msg('', 'Mehwish at Floor', 'Floor support', '11:05', 'Fixed in floord 0.14.2. Once your server updates, the column refreshes on the next hello, within a minute.', True))
    release = (f'<div style="display:flex;align-items:center;gap:12px;padding:12px 14px;border-radius:10px;border:1px solid {LINE};background:rgba(255,255,255,.02)">{icon_tile("release", GREEN, 30)}'
               f'<div style="display:flex;flex-direction:column;gap:2px;flex:1"><span style="color:{INK};font-weight:500">floord 0.14.2</span><span style="color:{FAINT};font-size:12px">Your server runs 0.14.1. Update from Admin › Server.</span></div>{btn("Release notes", icon="docs")}</div>')
    reply = (f'<div style="display:flex;align-items:center;gap:10px;height:44px;padding:0 6px 0 14px;border-radius:10px;border:1px solid rgba(255,255,255,.09);background:rgba(255,255,255,.025);color:{FAINT}">'
             f'Reply, or say it still happens<span style="margin-left:auto;display:flex;gap:6px">{btn("Reopen")}{btn("Send", True, "send")}</span></div>')
    detail = f'''<section style="flex:1;min-width:0;border-radius:12px;background:#101112;border:1px solid {LINE};display:flex;flex-direction:column;overflow:hidden">
      <div style="height:52px;display:flex;align-items:center;gap:10px;padding:0 16px;border-bottom:1px solid rgba(255,255,255,.05)">{icon_tile("bug", "#f07178", 24)}<span style="color:{INK};font-weight:500">Connect column says “needs agent 0.2”</span>
        <span style="margin-left:auto;display:flex;gap:8px;align-items:center">{badge("Fixed", "green")}<span class="mono" style="color:{FAINT};font-size:12px">FB-2041</span></span></div>
      <div style="flex:1;min-height:0;padding:22px 26px;display:flex;flex-direction:column;gap:20px">
        <div style="display:flex;gap:8px">{tl}</div>
        {release}
        <div style="display:flex;flex-direction:column;gap:18px">{thread}</div>
        <div style="margin-top:auto">{reply}</div>
      </div></section>'''
    return board('9D · Your feedback, and what happened to it', sidebar, lst + detail)


def gen_r5_mark():
    from gen_r5 import MARK
    return MARK.replace('width="18" height="18"', 'width="15" height="15"')


# --- 9E · Floor's triage inbox (super admins) ---------------------------------------------------------------------------------

def triage():
    FB_ACTIVE[0] = False
    side_html = gen_r6.admin_side().replace(nav_row('Teams', None, True, child=True), nav_row('Teams', None, child=True)).replace(
        nav_row('Audit log', 'docs'), nav_row('Feedback', 'inbox', True, '12') + nav_row('Audit log', 'docs'))
    rows = [('Bug', 'Connect column shows old agent version', 4, 'Yarrel, Lahore Transit +2', '10 min', 'New', True),
            ('Bug', 'Map blank on Firefox 133', 2, 'Yarrel, Kiln', '1 h', 'Need more info', False),
            ('Idea', 'Reboot many devices at once', 64, '31 teams', 'Dec 2', 'Planned', False),
            ('Bug', 'Usage chart shows yesterday twice', 1, 'Lahore Transit', 'Dec 8', 'Looking into it', False),
            ('Question', 'Two projects for one device?', 1, 'Kiln', 'Dec 9', 'New', False),
            ('Bug', 'Claim code expires a minute early', 3, 'Yarrel, Nexa +1', 'Dec 7', 'New', False)]
    cols = 'grid-template-columns:minmax(0,1fr) 46px 140px 56px 118px'
    hd = ''.join(f'<span>{h}</span>' for h in ['Report', 'Count', 'From', 'Last', 'Status'])
    body = f'<div style="display:grid;{cols};gap:14px;align-items:center;height:36px;padding:0 16px;border-bottom:1px solid {LINE};color:{FAINT};font-size:12px">{hd}</div>'
    for k, title, n, frm, last, st, cur in rows:
        i, c = KIND[k]
        body += (f'<div style="display:grid;{cols};gap:14px;align-items:center;height:52px;padding:0 16px;border-bottom:1px solid rgba(255,255,255,.04);{"background:rgba(255,255,255,.05)" if cur else ""}">'
                 f'<span style="display:flex;align-items:center;gap:10px;min-width:0">{ic(P[i], 14, c)}<span style="color:{INK};white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{title}</span></span>'
                 f'<span class="n" style="color:{SOFT}">{n}</span><span style="color:{MUTED};white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{frm}</span><span class="n" style="color:{MUTED}">{last}</span><span>{badge(st, STATUS[st], False)}</span></div>')
    inbox = (f'<div style="border:1px solid {LINE};border-radius:12px;background:rgba(255,255,255,.018);overflow:hidden">'
             f'<div style="height:50px;display:flex;align-items:center;gap:8px;padding:0 12px">{seg(["Needs triage", "All", "Mine"], "Needs triage")}{sel("Kind", "Any")}{sel("Area", "Any")}</div>{body}</div>')
    summary = (f'<div style="display:flex;gap:12px;padding:14px 16px;border-radius:10px;border:1px solid {LINE};background:rgba(255,255,255,.02)">'
               f'<span style="width:26px;height:26px;border-radius:8px;flex-shrink:0;background:rgba(125,135,232,.14);display:flex;align-items:center;justify-content:center">{ic(P["spark"], 13, fill="#9aa4ff")}</span>'
               f'<span style="color:{TEXT};line-height:1.55">Ask Floor grouped 4 reports from 4 teams. All of them point to <span class="mono">GET …/connect</span> returning 500 for devices updated after their claim. Request ids match one stack trace in floord’s logs.</span></div>')
    reports = ''.join(f'<div style="display:flex;align-items:center;gap:10px;padding:9px 0;{"border-top:1px solid rgba(255,255,255,.04)" if j else ""}">{avatar(a, 22)}'
                      f'<div style="display:flex;flex-direction:column;gap:2px;min-width:0;flex:1"><span style="color:{TEXT};white-space:nowrap;overflow:hidden;text-overflow:ellipsis">{q}</span><span style="color:{FAINT};font-size:12px">{w}</span></div>{ic(P["image"], 13, FAINT)}</div>'
                      for j, (a, q, w) in enumerate([('SK', '“says needs agent 0.2 but it runs 0.2.1”', 'Sara Khan, Yarrel · 10 min'), ('UA', '“Connect Off on every updated gateway”', 'Usman Ali, Lahore Transit · 1 h'),
                                                     ('NB', '“shell gives no_answer after OTA”', 'Nida B., Kiln · 3 h')]))
    detail = panel('Connect column shows old agent version', f'''<div style="display:flex;flex-direction:column;gap:14px">
        <div style="display:flex;gap:8px;flex-wrap:wrap">{badge("Bug", "red", False)}{chip("Connect")}{chip("floord 0.14.1")}{chip("4 teams")}<span style="margin-left:auto;display:flex;align-items:center;gap:6px;color:{MUTED};font-size:12px">{avatar("MS", 20)}Mehwish</span></div>
        {summary}
        <div style="display:flex;flex-direction:column"><span style="color:{FAINT};font-size:12px;padding-bottom:4px;display:flex">4 reports, merged<span style="margin-left:auto">1 more</span></span>{reports}</div>
        {kv([('Request ids', '<span class="mono">req_7Hq9, req_8Kc1 +2</span>'), ('Linked issue', '<span class="mono">floor#212</span>')])}
      </div>''', pad='12px 20px 14px', foot=f'{btn("Merge another", icon="merge")}<span style="margin-left:auto;display:flex;gap:8px">{btn("Open issue", icon="git")}{btn("Reply to all 4", True, "send")}</span>')
    head_html = page_title('Feedback', 'Every report and request from every team on this server, grouped by what it’s about.', btn('Export', icon='download'))
    stats = ''.join(gen_r6.stat(l, ic_, v, u, f) for l, ic_, v, u, f in [('Needs triage', 'inbox', '12', 'reports', '5 bugs, 4 ideas, 3 questions'), ('First reply', 'clock', '38', 'min', 'Median, last 30 days'),
                                                                       ('Fixed this month', 'check', '27', 'bugs', 'Reporters told when it shipped'), ('Top request', 'vote', '64', 'votes', 'Reboot many devices at once')])
    body_html = f'''<div style="flex:1;min-height:0;padding:22px 24px 20px 28px;display:flex;flex-direction:column;gap:16px">
      {head_html}
      <div style="display:grid;grid-template-columns:repeat(4,1fr);gap:12px">{stats}</div>
      <div style="flex:1;min-height:0;display:grid;grid-template-columns:minmax(0,1fr) 420px;gap:14px;align-items:start">{inbox}{detail}</div>
    </div>'''
    return board('9E · Floor’s side: triage every report, grouped', side_html, plain_pane(['Admin', 'Feedback'], body_html, lbl='Feedback inbox'))


# --- 9F · States ---------------------------------------------------------------------------------------------------------------

def states():
    def cell(tag, icon_html, title, desc, actions, extra=''):
        return (f'<div style="border:1px solid {LINE};border-radius:12px;background:rgba(255,255,255,.018);display:flex;flex-direction:column;overflow:hidden">'
                f'<div style="height:40px;display:flex;align-items:center;padding:0 16px;border-bottom:1px solid {LINE};color:{MUTED};font-size:12px">{tag}</div>'
                f'<div style="flex:1;display:flex;flex-direction:column;align-items:center;justify-content:center;text-align:center;gap:12px;padding:20px 40px">'
                f'{icon_html}<span style="color:{INK};font-size:15px;font-weight:600;letter-spacing:-.01em;margin-top:4px">{title}</span>'
                f'<span style="color:{MUTED};line-height:1.55;max-width:340px">{desc}</span>{extra}<div style="display:flex;gap:8px;margin-top:4px">{actions}</div></div></div>')
    toast = (f'<div style="display:flex;align-items:center;gap:12px;padding:12px 14px;border-radius:12px;background:#17181a;border:1px solid rgba(255,255,255,.1);box-shadow:0 16px 36px -12px rgba(0,0,0,.7);text-align:left;width:340px;box-sizing:border-box">'
             f'<span style="width:28px;height:28px;border-radius:99px;background:rgba(76,195,138,.14);display:flex;align-items:center;justify-content:center;flex-shrink:0">{ic(P["check"], 14, GREEN, 2.4)}</span>'
             f'<div style="display:flex;flex-direction:column;gap:2px;flex:1"><span style="color:{INK};font-weight:500">Report sent, FB-2041</span><span style="color:{FAINT};font-size:12px">Median first reply: 38 min</span></div><span style="color:{MUTED};font-size:12.5px">View</span></div>')
    notif = (f'<div style="display:flex;gap:12px;padding:12px 14px;border-radius:12px;border:1px solid {LINE};background:rgba(255,255,255,.02);text-align:left;width:340px;box-sizing:border-box">'
             f'<span style="width:28px;height:28px;border-radius:99px;flex-shrink:0;background:#16301f;display:flex;align-items:center;justify-content:center">{gen_r5_mark()}</span>'
             f'<div style="display:flex;flex-direction:column;gap:3px"><span style="color:{INK};font-weight:500">Floor replied to your report</span><span style="color:{MUTED};font-size:12.5px;line-height:1.45">“Fixed in floord 0.14.2. Once your server updates…”</span></div></div>')
    cells = (cell('Sent', halo('send', GREEN), 'It’s with Floor now', 'A toast confirms it, with the number to quote. Nothing else interrupts you.', '', toast)
             + cell('Reply', halo('bell', GREEN), 'You hear back where you are', 'Replies show in the bell, on the report, and by email. The sidebar’s Feedback gets a dot.', '', notif)
             + cell('Shipped', halo('release', GREEN), 'Your request shipped', '“Dark mode for the docs” is live. You and 21 others who voted get this note once.', btn('See what changed', True, 'docs'))
             + cell('No feedback yet', halo('bug', FAINT), 'Nothing sent yet', 'Found a bug or missing something? ⌘. from any page sends it with the page attached.', btn('Report a bug', True, 'bug') + btn('Request a feature', icon='idea'))
             + cell('Offline', halo('cloud-off', '#e9b45a'), 'Saved, sends when you’re back', 'The connection dropped. Your report and screenshot are kept in this browser and go out on their own.', btn('Keep editing'))
             + cell('Merged', halo('merge', FAINT), 'Joined with a report like it', 'Floor merged yours into “Connect column shows old agent version”. You still get every update.', btn('Open the report', True, 'right')))
    rules = ''.join(f'<span style="display:flex;align-items:center;gap:8px;color:{MUTED}">{ic(P["check"], 13, GREEN, 2)}{r}</span>' for r in ['Attach context by default, let people turn it off', 'Always say what happens next', 'Close the loop when it ships'])
    body = f'''<div style="width:1440px;height:900px;box-sizing:border-box;padding:40px;background:#0b0c0d;font-family:Inter,system-ui,sans-serif;font-size:13px;color:{TEXT};display:flex;flex-direction:column;gap:22px">
      <div style="display:flex;flex-direction:column;gap:10px"><span style="color:{INK};font-size:22px;font-weight:600;letter-spacing:-.02em">Feedback states</span><div style="display:flex;gap:24px">{rules}</div></div>
      <div style="flex:1;display:grid;grid-template-columns:repeat(3,1fr);grid-template-rows:1fr 1fr;gap:14px">{cells}</div>
    </div>'''
    return head('9F · Feedback states: sent, reply, shipped, empty, offline, merged') + body + tail()


BOARDS = {'R9-Quick': quick, 'R9-Bug': bug_report, 'R9-Requests': requests, 'R9-Mine': mine, 'R9-Triage': triage, 'R9-States': states}

if __name__ == '__main__':
    only = sys.argv[1:]
    for name, fn in BOARDS.items():
        if only and name not in only:
            continue
        html = fn()
        open(os.path.join(OUT, name + '.dc.html'), 'w').write(forest(html))
        open(os.path.join(OUT, name + '-Light.dc.html'), 'w').write(light(html).replace('<title>9', '<title>Light · 9'))
    print('ok')
