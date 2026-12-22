"""Writes the Floor design system's files under /home/user/ds/project."""
import json, os, shutil, subprocess, datetime
from fl import icon as I, mark, lockup, standalone_svg, PROJECT_COLORS, ICONS
import tokens as T
import comps

OUT = '/home/user/ds/project'
SHA = subprocess.run(['git', '-C', '/home/user/floor', 'rev-parse', '--short', 'origin/main'], capture_output=True, text=True).stdout.strip()
NOW = datetime.datetime.now(datetime.timezone.utc).replace(microsecond=0).isoformat().replace('+00:00', 'Z')
DATE = NOW[:10]

def w(path, text):
    p = os.path.join(OUT, path)
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, 'w') as f:
        f.write(text)

# ---- tokens ----
tj = T.tokens_json(SHA, DATE)
w('tokens.json', json.dumps(tj, indent=2, ensure_ascii=False) + '\n')
w('tokens.css', T.tokens_css(tj))

# ---- fonts ----
os.makedirs(f'{OUT}/fonts', exist_ok=True)
for fam, file, _ in T.FONTS:
    pkg = 'inter' if fam.startswith('Inter') else 'geist-mono'
    shutil.copyfile(f'/home/user/floor/console/node_modules/@fontsource-variable/{pkg}/files/{file}', f'{OUT}/fonts/{file}')

# ---- components ----
for entry in comps.C:
    name, group, height, readme, body = entry[:5]
    opts = entry[5] if len(entry) > 5 else {}
    w(f'components/{name}/README.md', readme)
    w(f'components/{name}/preview.html', comps.preview(name, group, height, body, ground=opts.get('ground', False)))

# ---- assets: logos and icons (SVG files; uploaded as assets) ----
LOGOS = {
 'floor-lockup-dark.svg': standalone_svg('lockup', 'dark'),
 'floor-lockup-light.svg': standalone_svg('lockup', 'ink'),
 'floor-lockup-small-dark.svg': standalone_svg('lockup', 'dark', small=True),
 'floor-lockup-small-light.svg': standalone_svg('lockup', 'ink', small=True),
 'floor-mark-dark.svg': standalone_svg('mark', 'dark'),
 'floor-mark-light.svg': standalone_svg('mark', 'ink'),
 'floor-mark-small-dark.svg': standalone_svg('mark', 'dark', small=True),
 'floor-mark-small-light.svg': standalone_svg('mark', 'ink', small=True),
 'floor-app-icon.svg': standalone_svg('mark', 'dark', tile=True),
}
ICON_SET = ['house', 'cpu', 'code', 'database', 'key-round', 'message-square', 'activity', 'sliders-horizontal',
            'search', 'book-open', 'sparkle', 'plus', 'chevron-right', 'chevron-down', 'chevrons-up-down', 'check', 'x',
            'copy', 'ellipsis', 'arrow-up-right', 'circle-alert', 'triangle-alert', 'info', 'refresh-cw', 'rotate-ccw',
            'terminal', 'rocket', 'git-branch', 'git-commit-horizontal', 'map', 'package', 'camera', 'bell', 'users',
            'download', 'upload', 'trash-2', 'tag', 'wifi', 'wifi-off', 'battery-medium', 'thermometer', 'lightbulb', 'router']
ASSET_DIR = '/home/user/ds/assets'
os.makedirs(f'{ASSET_DIR}/Logos', exist_ok=True)
os.makedirs(f'{ASSET_DIR}/Icons', exist_ok=True)
for n, s in LOGOS.items():
    open(f'{ASSET_DIR}/Logos/{n}', 'w').write(s)
for n in ICON_SET:
    join = 'stroke-linejoin="round"' if n == 'sparkle' else 'stroke-linecap="round" stroke-linejoin="round"'
    sw = '1.75'
    open(f'{ASSET_DIR}/Icons/{n}.svg', 'w').write(
        f'<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#8a8f98" stroke-width="{sw}" {join}>{ICONS[n]}</svg>')

w('assets/Logos/README.md', """# Logos

Parquet, Floor's mark, and the lockup with the "floor" wordmark, exported from console/src/components/brand/logo-paths.ts with the colours of FloorLogo.tsx. Each file carries its own colours (no `currentColor`).

- `floor-lockup-dark.svg`, `floor-mark-dark.svg` — snow boards (#F2F4F7, `logo-snow`) and a Signal green lit tile (#4CC38A, `logo-signal-green`), for dark grounds such as `background` in Graphite.
- `floor-lockup-light.svg`, `floor-mark-light.svg` — ink boards (#14171C, `logo-ink`) and a Floor green lit tile (#2B6A3F, `logo-floor-green`), for light grounds.
- `*-small-*.svg` — the small master for 24px and below (wider seams, square inner corners): favicons, the 18px sidebar mark.
- `floor-app-icon.svg` — the dark mark on an ink rounded square (corner 24% of the side), for app icons and avatars.
""")
w('assets/Icons/README.md', """# Icons

The console's icons are lucide (lucide-react 1.67.0, a dependency of the console); these files are the set the shell and the common actions use, drawn on a 24px grid at stroke 1.75 in #8a8f98 (`muted-foreground` in Graphite; 3.3:1 on white, so they also read on Porcelain). In a page, use the same lucide name inline with `stroke="currentColor"` so the icon takes the text colour.

- Sidebar groups: `house` (Home), `cpu` (Fleet), `code` (Code), `database` (Data), `key-round` (Auth), `message-square` (Messages), `activity` (Watch), `sliders-horizontal` (Settings), `book-open` (Docs).
- `sparkle` is not lucide: it is Floor's own four-point star for Ask Floor (components/assistant/Sparkle.tsx), stroke 1.75 with round joins.
- Everything else by its lucide name: search, plus, chevrons, check, x, copy, ellipsis, arrow-up-right, circle-alert, triangle-alert, info, refresh-cw, rotate-ccw, terminal, rocket, git-branch, git-commit-horizontal, map, package, camera, bell, users, download, upload, trash-2, tag, wifi, wifi-off, battery-medium, thermometer, lightbulb, router.
""")

# ---- brand book ----
README = """Floor is an open platform for connected products: devices, their data and the apps beside them, run from one console. The console's look is **Graphite** (dark, the default) and **Porcelain** (light), from the same token names: calm panes on a near-black ground, pills for tabs, chips and buttons, and Floor green for status, focus and the one primary action.

## Voice and words

- Use plain words and sentence case. Name things by what they do: Connect, Claim a device, Roll back, New release. No internal terms (manifest, policy, ringing) on screen; Floor Connect taught us that a feature reads best with the fewest screens and words.
- Speak to the reader as "you"; say what happened and what to do next: "There's no project “sl-old”. It may have been deleted, or the link has a typo."
- Name the consequence before a risky step: "This is staging. It has its own database, devices, files and secrets. Nothing here touches production." A danger confirmation ends with "This can't be undone."
- Buttons: one to three words, verb first ("Save changes", "Delete project"). Errors: what failed, with the thing's name, then the fix ("Couldn't reach SL-GW-0141. It was last seen 3 h ago. Check its power, then try again.").
- Numbers in tabular figures (`fl-num`), short units with a space (30 s, 2 h, 1.2 GB), recent times relative ("2 min ago"), older ones as clock times in the reader's time zone. IDs, hosts and hashes in Geist Mono.
- No emoji, no exclamation marks, no filler.

## Colour

- Two themes share every name: Graphite on `:root` and `[data-theme="dark"]`, Porcelain on `[data-theme="light"]`. Never hard-code a hex that a token holds.
- Grounds: the sidebar sits on `background`; each page sits in a pane of `card` with a 1px `border`, 8px (`space-2`) from the window and the sidebar. Things that float (menus, select lists, dialogs, sheets, toasts, the command menu) sit on `popover` with `float-shadow`.
- Text ramp, strongest first: `heading` / `ink`, `foreground`, `subtle`, `muted-foreground`, `faint`. All pass 4.5:1 on `card` in both themes; `faint` is 4.4:1 on `popover` in Graphite, so set text inside menus in `muted-foreground` or stronger.
- Floor green: `primary` fills the one primary action in a view (and checked checkboxes, radios, switches); `brand` marks the current nav icon, the focus `ring`, a selected check and chart series 1. No green headers, green cards or green page washes; `accent` is the only green wash, for a highlighted command row or a brand badge.
- Status: `success` online and done, `warning` waiting, degraded or not production, `destructive` offline, failed or irreversible, `info` updating. Each status carries a word or an icon as well as its colour: green and red sit at about the same lightness in Graphite.
- Danger buttons are `destructive-solid` with white text: 4.47:1 in Graphite, a hair under 4.5:1, so keep their labels at 13.5px medium or larger.
- Projects pick one of eight colours (`project-violet` … `project-sea`) for their dot, tile and the band behind the project's name on phones.
- Code blocks and terminals stay dark in both themes (`navy`).

## Type

- Inter Variable for everything, with `cv11` and `ss01` on (single-storey a, open digits); Geist Mono Variable for code, IDs and terminals. Both are in `fonts/`.
- The base is 13.5px on 1.55 with -0.006em tracking (`type-ui`); reading text is 14px (`type-body`); meta is 13px (`type-small`); labels and badges are 12px medium (`type-label`).
- One `type-title-1` (24px, 600) per page, from the PageHeader; `type-title-2` (22px) for the subject of a detail view; `type-title-3` (17px) for sections and sheets; `type-heading` (14px, 500) for card titles; `type-display` (28px, 500) for the numbers people watch.
- Headings tighten (-0.015em, -0.022em at 24px and up); weights stay at 400, 500 and 600, never 700.

## Space, shape and depth

- A 4px grid. The shell gap is `space-2`; cards pad `space-4`; page sections are `space-6` apart; the page pads `space-7` at the top, `space-8` at the sides and `space-14` at the bottom, inside its pane.
- Corners grow with the surface: `radius-md` for fields and menu items, `radius-lg` for menus and the project pill, `radius-xl` for panes, cards and toasts, `radius-2xl` for dialogs and the command menu, `radius-full` for every button, badge, tab and switch.
- Borders, not shadows: panes and cards are separated by a 1px `border` and `divider` hairlines; only floating layers cast `float-shadow`. Primary buttons carry `primary-highlight`, a lit top edge.

## Layout

- The shell: the 236px sidebar, then the page's pane, then on screens 1280px and wider the 360px Ask Floor column. The devices pages add a 400px list pane before the detail pane. Below 1024px the sidebar becomes a drawer behind a 64px phone bar.
- Every pane starts with a 48px header: the project pill, where you are (group › page), the environment pill when it isn't production, and Ask Floor.
- Pages grow to 1320px wide and fill their pane. Put status, facts and secondary actions in a right rail a third wide rather than leaving empty gutters around a narrow column.
- New project and other multi-step flows are full pages, not dialogs.

## States and motion

- Hover washes rows and quiet controls with `muted`; selected and pressed sit on `active`.
- Keyboard focus is a 2px solid `ring` outline 2px outside the control (5.8:1 on `card`); fields also turn their border `ring` with a 3px wash.
- Disabled controls drop to 50% (fields 60%) and lose the pointer; say why nearby when it isn't obvious.
- Loading pages show skeletons in the page's own shape; a spinner appears only inside the button or toast whose action is running.
- Empty lists say what is missing and give the one next action, with the CLI command when there is one. No illustrations.
- Colour and background change over 150ms; menus fade in from 95%; sheets slide over 200ms; nothing pulses or moves when reduced motion is on.

## Icons

- lucide outline icons, the console's own dependency: 16px in buttons, menus and fields, 15px at stroke 1.75 in the sidebar, 14px in small controls and chevrons. They take the text colour: `muted-foreground` at rest, `brand` for the current group.
- Ask Floor's mark is Floor's own four-point sparkle, not lucide's sparkles.
- Never emoji. The set the shell uses is in Assets › Icons.

## Logo

- Parquet: four boards in a basket weave around one lit tile, and the lowercase "floor" wordmark, drawn as outlines. Snow boards with a Signal green tile on dark grounds; ink boards with a Floor green tile on light ones; all white on a project's colour band. Below 25px use the small master.
- Use the files in Assets › Logos as they are: never recolour, outline, stretch or retype them.
- Inside the product the mark follows the theme, like `FloorMark` with no tone: fill its boards with `--logo-boards` and its lit tile with `--logo-lit`.

## Components

Each card shows the component in Graphite; switch the theme to see it in Porcelain. Classes are `fl-*` in `components/bundle.css`.

- Actions: Button, Kbd.
- Forms: Input (with Field, Label, hint and error, Textarea), Select, Checkbox, RadioGroup, Switch, SegmentedControl.
- Navigation: Sidebar, PaneHeader, PageHeader, Tabs, CommandMenu.
- Display: Card, StatTile, Table, Badge, StatusDot, Progress, KeyValue, CodeBlock, Terminal, Avatar.
- Feedback: Callout (and the tinted Alert), Toast, Skeleton, EmptyState.
- Overlays: Menu, Popover, Dialog, Sheet.
- Layout: AppShell, SettingsRow. Brand: Logo.

Intentional additions, drawn inline in the console today or asked for in review: StatTile and Progress (home and usage pages), Skeleton and EmptyState (loading and empty states on every page), SettingsRow (settings as rows in cards), KeyValue (detail rails), Terminal (Floor Connect), the neutral Callout (preferred over tinted banners), and the `is-hover`, `is-focus`, `is-pressed` classes that let a still picture show a state.

## Using it on a design canvas

Link `tokens.css`, then `components/bundle.css`. Put `class="fl"` on the root element (and `data-theme="light"` for Porcelain), set text with the `type-*` classes, take padding, gaps and corners from the `space-*` and `radius-*` tokens, and build controls from the `fl-*` classes with real `<button>`, `<a href>`, `<input>` and `<label>` elements.

## Not synced

- From console/src/index.css: `--ground: none` (not a colour) and the Tailwind `@theme` aliases (`--color-*`), which only rename these tokens. Noto Nastaliq Urdu (Urdu text) is not copied.
- Components are static renditions, hand-written from console/src/components/ui and layout: the console builds them on @ui-sdk/react, and the bundle that would mount them live was not built. Not drawn yet: the assistant's Bubble, Message, Trace and Questionnaire, Collapsible, ScrollArea, single Toggle, MasterDetail and the map.
"""
w('README.md', README)

# ---- cover ----
def cover():
    # Pinwheel parquet cells (the mark's construction: floor 80, boards 51.5 x 28.5, seams 4, lit tile 19), scaled by k.
    k = 1.6
    cell = 80 * k
    gap = 16
    def pinwheel(ox, oy, cls, lit=None):
        L, W_, s, t = 51.5 * k, 28.5 * k, 4 * k, 19 * k
        rects = [
            (0, 0, L, W_),                     # top board, horizontal
            (L + s, 0, W_, L),                 # right board, vertical
            (cell - L, L + s, L, W_),          # bottom board, horizontal
            (0, W_ + s, W_, L),                # left board, vertical
        ]
        out = ''.join(f'<rect class="{cls} board" x="{ox + x:.1f}" y="{oy + y:.1f}" width="{w_:.1f}" height="{h:.1f}"/>' for x, y, w_, h in rects)
        if lit:
            c = (cell - t) / 2
            out += f'<rect class="{lit} board" x="{ox + c:.1f}" y="{oy + c:.1f}" width="{t:.1f}" height="{t:.1f}"/>'
        return out
    cells = ''
    plan = [('brand', None), ('green', None), ('deep', None), ('green', None), ('tint', 'lit'), ('green', None)]
    i = 0
    for r in range(2):
        for c in range(3):
            cls, lit = plan[i]; i += 1
            cells += pinwheel(32 + c * (cell + gap), 8 + r * (cell + gap), cls, lit)
    return f'''<!-- @dsCard height=288 -->
<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>Floor</title>
<style>
  html, body {{ margin:0; height:100%; }}
  body {{ background:var(--background); color:var(--heading); font-family:var(--font-sans); overflow:hidden; }}
  .cover {{ position:relative; height:288px; overflow:hidden; }}
  .art {{ position:absolute; top:0; left:480px; width:480px; height:288px; overflow:hidden; }}
  .art svg {{ display:block; width:480px; height:288px; }}
  .green {{ fill:var(--primary); }}
  .brand {{ fill:var(--brand-light); }}
  .deep {{ fill:var(--heading); }}
  .tint {{ fill:var(--accent-border); }}
  .lit {{ fill:var(--logo-signal-green); }}
  .board {{ rx:var(--radius-xs); }}
  .words {{ position:absolute; left:var(--space-8); bottom:var(--space-7); max-width:440px; }}
  .name {{ margin:0; font-size:120px; line-height:.92; font-weight:600; letter-spacing:-.045em; color:var(--heading); }}
  .tag {{ margin:var(--space-3) 0 0 6px; font-size:14px; line-height:20px; color:var(--muted-foreground); }}
</style>
</head>
<body>
<div class="cover">
<div class="art" aria-hidden="true">
<svg viewBox="0 0 480 288" width="480" height="288">
<!--
  blocks      six 128-unit parquet cells: four Floor green (primary) and brand-light, one heading (snow on Graphite, ink on Porcelain, as the logo flips), one accent-border tint holding the Signal green lit tile; about 40% of 960x288
  arrangement a flush 3 x 2 grid of cells from x=512, space-4 gutters, the second row ending space-2 above the bottom edge
  pattern     the mark's own construction ("four boards in a basket weave around one lit tile"): each cell is four boards turned a quarter each time; only one cell's hole is lit, as in the logo
  scales      cells 80 x 1.6 = 128 (the mark's floor), seams 4 x 1.6, gutters space-4 (16), board corners radius-xs (5)
-->
{cells}
</svg>
</div>
<div class="words">
<h1 class="name">Floor</h1>
<p class="tag">An open platform for connected products.</p>
</div>
</div>
</body>
</html>
'''
w('components/Cover/preview.html', cover())

# ---- index (sent last) ----
index = {"v": 3, "layout": "files", "createdOnFiles": {"v": 1, "at": NOW}, "title": "Floor", "namespace": "Floor",
         "libraries": [], "sections": {}, "groups": ["Logos", "Icons"],
         "assetGroups": {"Logos": {"name": "Logos", "tile": "l", "order": [], "files": {}},
                         "Icons": {"name": "Icons", "tile": "xs", "order": [], "files": {}}},
         "blobs": {}, "docs": {"readme": "project/README.md", "sections": []},
         "lastChange": {"by": "Ali", "at": NOW, "via": f"GitHub · alihussnainrb/floor@{SHA}",
                        "note": "First sync from the console: tokens, fonts, logos, icons, 34 component cards."}}
json.dump(index, open('/home/user/ds/index.draft.json', 'w'), indent=2)
print('ok', SHA, NOW, len(comps.C), 'components;', len(LOGOS), 'logos;', len(ICON_SET), 'icons')
