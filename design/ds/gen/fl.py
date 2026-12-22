"""Shared pieces for the Floor design system and the round 10 boards: icons, logo, colours."""
import json, re, subprocess

ICONS = json.load(open('/home/user/ds/tools/icons.json'))
# The console's own assistant mark (components/assistant/Sparkle.tsx).
ICONS['sparkle'] = '<path d="M12 3l1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8z"/>'

def icon(name, size=16, stroke=1.75, cls='', style='', label=None):
    body = ICONS[name]
    a11y = f'role="img" aria-label="{label}"' if label else 'aria-hidden="true"'
    c = f' class="{cls}"' if cls else ''
    st = f' style="{style}"' if style else ''
    join = ' stroke-linejoin="round"' if name == 'sparkle' else ' stroke-linecap="round" stroke-linejoin="round"'
    return (f'<svg{c} width="{size}" height="{size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" '
            f'stroke-width="{stroke}"{join} {a11y}{st}>{body}</svg>')

def _logo_paths():
    src = subprocess.run(['git', '-C', '/home/user/floor', 'show', 'origin/main:console/src/components/brand/logo-paths.ts'],
                         capture_output=True, text=True, check=True).stdout
    out = {}
    for m in re.finditer(r"export const (\w+) = \{(.*?)\} as const", src, re.S):
        body = m.group(2)
        out[m.group(1)] = {k: v for k, v in re.findall(r"(\w+): '([^']*)'", body)}
    return out

LOGO = _logo_paths()
INK, SNOW, FLOOR_GREEN, SIGNAL_GREEN = '#14171C', '#F2F4F7', '#2B6A3F', '#4CC38A'

def tone_colours(tone):
    if tone == 'theme':
        return ('var(--logo-boards)', 'var(--logo-lit)')
    return (SNOW, SIGNAL_GREEN) if tone == 'dark' else (INK, FLOOR_GREEN)

def _fill(c):
    # Theme-following colours go in style, so var() resolves in every browser.
    return f'style="fill:{c}"' if c.startswith('var(') else f'fill="{c}"'

def mark(size=18, tone='theme', label=None, board=None, light=None):
    m = LOGO['MARK_SMALL'] if size < 25 else LOGO['MARK']
    b, l = tone_colours(tone)
    if board: b = board
    if light: l = light
    a11y = f'role="img" aria-label="{label}"' if label else 'aria-hidden="true"'
    return (f'<svg width="{size}" height="{size}" viewBox="{m["viewBox"]}" {a11y} style="display:block;flex-shrink:0">'
            f'<path d="{m["boards"]}" {_fill(b)}/><path d="{m["light"]}" {_fill(l)}/></svg>')

def lockup(height=24, tone='theme', label='Floor'):
    l = LOGO['LOCKUP_SMALL'] if height < 25 else LOGO['LOCKUP']
    _, _, w, h = [float(x) for x in l['viewBox'].split()]
    width = round(height * w / h, 2)
    b, li = tone_colours(tone)
    a11y = f'role="img" aria-label="{label}"' if label else 'aria-hidden="true"'
    return (f'<svg width="{width}" height="{height}" viewBox="{l["viewBox"]}" {a11y} style="display:block;flex-shrink:0">'
            f'<path d="{l["boards"]}" {_fill(b)}/><path d="{l["light"]}" {_fill(li)}/><path d="{l["word"]}" {_fill(b)}/></svg>')

def standalone_svg(kind, tone, small=False, tile=False):
    """Logo files for the asset store: exact paths from logo-paths.ts."""
    key = {'mark': 'MARK', 'lockup': 'LOCKUP'}[kind] + ('_SMALL' if small else '')
    l = LOGO[key]
    b, li = tone_colours('dark' if tile else tone)
    paths = f'<path d="{l["boards"]}" fill="{b}"/><path d="{l["light"]}" fill="{li}"/>'
    if 'word' in l:
        paths += f'<path d="{l["word"]}" fill="{b}"/>'
    if tile:
        # The app icon: the mark on an ink rounded square (FloorMark tile: radius 0.24, mark 0.62 of the tile).
        x, y, w, h = [float(v) for v in l['viewBox'].split()]
        size = w / 0.62
        off = (size - w) / 2
        return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {size:.2f} {size:.2f}" width="512" height="512">'
                f'<rect width="{size:.2f}" height="{size:.2f}" rx="{size*0.24:.2f}" fill="{INK}"/>'
                f'<g transform="translate({off - x:.2f} {off - y:.2f})">{paths}</g></svg>')
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{l["viewBox"]}">{paths}</svg>'

PROJECT_COLORS = [('violet', '#6941c6', 'Violet'), ('orange', '#dc6803', 'Orange'), ('blue', '#1570ef', 'Blue'),
                  ('green', '#079455', 'Green'), ('pink', '#dd2590', 'Pink'), ('red', '#c4320a', 'Red'),
                  ('indigo', '#444ce7', 'Indigo'), ('sea', '#0e9384', 'Sea')]
