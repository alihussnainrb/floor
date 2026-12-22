"""Floor's tokens, exactly as console/src/index.css (origin/main) declares them, plus usage notes."""
import json, re
from fl import PROJECT_COLORS

# name: (dark, light, usage). Order follows index.css.
COLORS = [
 ('background', '#08090a', '#f4f4f6', 'The ground: the sidebar sits on it and the panes float above it, 8px in from every edge.'),
 ('foreground', '#d0d3d8', '#2a2c31', 'Default text on `card`, `background` and `popover`.'),
 ('card', '#101112', '#ffffff', 'Panes and cards: the surface almost everything sits on.'),
 ('card-foreground', '#e3e4e6', '#2a2c31', 'Text on a card that needs a step more weight than `foreground`.'),
 ('popover', '#17181a', '#ffffff', 'What floats: menus, select lists, dialogs, sheets, toasts and the command menu.'),
 ('popover-foreground', '#e3e4e6', '#2a2c31', 'Text on `popover`.'),
 ('field', 'rgba(255, 255, 255, 0.03)', '#ffffff', 'Inputs, selects and segmented controls: a touch lighter than the pane they sit on (white on Porcelain).'),
 ('brand', '#4f9e6a', '#2b6a3f', 'Floor green as a mark: the current nav icon, a selected check, chart series 1, the command menu caret. Not for fills behind text.'),
 ('brand-light', '#6fb487', '#3d8a55', '`brand` under the pointer, and the light end of the team tile.'),
 ('primary', '#2b6a3f', '#2b6a3f', 'The one primary action in a view: primary buttons, checked checkboxes, radios and switches.'),
 ('primary-hover', '#337a4a', '#235a34', '`primary` under the pointer.'),
 ('primary-foreground', '#ffffff', '#ffffff', 'Text and icons on `primary` and `primary-hover` (6.7:1 or better in both themes).'),
 ('accent', 'rgba(79, 158, 106, 0.12)', '#eaf3ec', 'A soft green wash: the highlighted command-menu row, brand badges, info callouts.'),
 ('accent-border', 'rgba(79, 158, 106, 0.32)', '#c6dfcd', 'The edge of an `accent` wash.'),
 ('accent-foreground', '#86c79b', '#245c36', 'Green text on `accent` (brand badges, a selected row\'s hint).'),
 ('secondary', 'rgba(255, 255, 255, 0.04)', '#ffffff', 'Secondary buttons\' fill.'),
 ('secondary-foreground', '#e3e4e6', '#2a2c31', 'Text on secondary buttons.'),
 ('muted', 'rgba(255, 255, 255, 0.045)', '#f3f3f6', 'The hover wash on rows, nav items, menu items and ghost buttons.'),
 ('muted-foreground', '#8a8f98', '#5f636a', 'Secondary text on `card` and `popover`: descriptions, column headings, meta.'),
 ('ink', '#f7f8f8', '#16171a', 'The strongest text: the current nav row, values, the last breadcrumb.'),
 ('heading', '#f7f8f8', '#16171a', 'Headings, labels and what people type into fields.'),
 ('subtle', '#b4b8bf', '#3a3d43', 'Quiet text that is still read: nav rows, dialog descriptions, toast bodies, kbd keys.'),
 ('faint', '#7a7f87', '#6b6f76', 'The quietest text that still reads at 4.5:1 on `card`: placeholders, timestamps, group labels.'),
 ('navy', '#0a0b0c', '#16171a', 'Code blocks and terminals: dark in both themes, with white text.'),
 ('attention', '#0d0e10', '#16171a', 'A dark tile that must stand out from the pane (a pairing code, a key shown once).'),
 ('shell', 'rgba(255, 255, 255, 0.02)', '#fafafb', 'A faint wash for a group inside a pane.'),
 ('inner', 'rgba(255, 255, 255, 0.025)', '#f7f7f9', 'Wells inside a card: a card footer strip, a quoted value, a read-only box.'),
 ('active', 'rgba(255, 255, 255, 0.07)', '#ececf0', 'Selected and pressed: the current nav row, the selected tab, a pressed toggle, kbd keys.'),
 ('capsule', 'rgba(16, 17, 18, 0.85)', 'rgba(255, 255, 255, 0.85)', 'Bars that float over scrolling content (the phone top bar), with a backdrop blur.'),
 ('border', 'rgba(255, 255, 255, 0.07)', '#e6e7eb', 'Edges of panes, cards, menus and quiet controls.'),
 ('divider', 'rgba(255, 255, 255, 0.05)', '#eeeff2', 'Hairlines inside a card: under its header, between table rows, around a footer strip.'),
 ('input', 'rgba(255, 255, 255, 0.1)', '#dcdde2', 'Field, checkbox and radio borders.'),
 ('ring', '#4f9e6a', '#2b6a3f', 'Keyboard focus: a 2px solid outline 2px outside the control; fields add a 3px wash at 20%.'),
 ('success', '#5aae78', '#237a43', 'Online, healthy, done: status text, dots and icons.'),
 ('success-bg', 'rgba(79, 158, 106, 0.12)', '#ecf8f1', 'The wash behind a success badge or icon chip.'),
 ('success-border', 'rgba(79, 158, 106, 0.3)', '#bfe6d0', 'The edge of a success badge.'),
 ('warning', '#e8b04f', '#a35a07', 'Waiting, degraded, needs a look: status text, dots, counts.'),
 ('warning-bg', 'rgba(226, 163, 54, 0.1)', '#fff8eb', 'The wash behind a warning badge, count or environment pill.'),
 ('warning-border', 'rgba(226, 163, 54, 0.28)', '#f3d9a4', 'The edge of a warning badge or environment pill.'),
 ('warning-ink', '#f0c372', '#7a3e0b', 'Text on `warning-bg` (the environment pill, a staging banner).'),
 ('destructive', '#f07878', '#c4321f', 'Offline, failed, errors, and actions that cannot be undone: text, dots, outlines.'),
 ('destructive-solid', '#d93d42', '#c4321f', 'The fill of a danger button, with white text.'),
 ('destructive-bg', 'rgba(235, 87, 87, 0.1)', '#fef3f2', 'The wash behind a danger badge, a highlighted danger menu item.'),
 ('destructive-border', 'rgba(235, 87, 87, 0.3)', '#fbcfc8', 'The edge of a danger badge or danger-outline button.'),
 ('info', '#8f98f2', '#3f4fbf', 'Updating, in progress, for your information.'),
 ('info-bg', 'rgba(125, 135, 232, 0.12)', '#eef0ff', 'The wash behind an info badge.'),
 ('violet', '#b4bcff', '#5a3db5', 'A tag colour that must not read as a status.'),
 ('chart-1', '#4f9e6a', '#2f8a4f', 'Chart series 1 (Floor green).'),
 ('chart-2', '#7d87e8', '#5e6ad2', 'Chart series 2.'),
 ('chart-3', '#e2a336', '#d69a2d', 'Chart series 3.'),
 ('chart-4', '#4fb6d9', '#2f8fb5', 'Chart series 4.'),
 ('chart-5', '#e06c9f', '#c2457d', 'Chart series 5.'),
 ('chart-grid', 'rgba(255, 255, 255, 0.05)', '#f0f0f3', 'Chart grid lines.'),
 ('logo-boards', '#f2f4f7', '#14171c', 'The logo\'s boards when it follows the theme: snow on dark, ink on light (FloorMark with no tone).'),
 ('logo-lit', '#4cc38a', '#2b6a3f', 'The logo\'s lit tile when it follows the theme: Signal green on dark, Floor green on light.'),
]
LOGO_COLORS = [
 ('logo-ink', '#14171c', 'The logo\'s boards on light grounds (components/brand/FloorLogo.tsx).'),
 ('logo-snow', '#f2f4f7', 'The logo\'s boards on dark grounds.'),
 ('logo-floor-green', '#2b6a3f', 'The lit tile on light grounds.'),
 ('logo-signal-green', '#4cc38a', 'The lit tile on dark grounds.'),
]

TYPE_GROUPS = [
 {'name': 'Titles', 'family': 'sans', 'styles': [
   {'name': 'type-display', 'fontSize': '28px', 'lineHeight': '34px', 'fontWeight': 500, 'letterSpacing': '-0.022em', 'sample': '298 of 312 online', 'usage': 'Big numbers on stat tiles, and the one hero line of an empty page.'},
   {'name': 'type-title-1', 'fontSize': '24px', 'lineHeight': '30px', 'fontWeight': 600, 'letterSpacing': '-0.022em', 'sample': 'Devices', 'usage': 'The page title (PageHeader), once per page.'},
   {'name': 'type-title-2', 'fontSize': '22px', 'lineHeight': '28px', 'fontWeight': 500, 'letterSpacing': '-0.01em', 'sample': 'SL-GW-0141', 'usage': 'The title of a detail view: a device, a deploy, a person.'},
   {'name': 'type-title-3', 'fontSize': '17px', 'lineHeight': '24px', 'fontWeight': 500, 'letterSpacing': '-0.015em', 'sample': 'Street Lights', 'usage': 'Section titles, the project name on its colour band, sheet titles.'},
   {'name': 'type-heading', 'fontSize': '14px', 'lineHeight': '20px', 'fontWeight': 500, 'letterSpacing': '-0.015em', 'sample': 'Fleet health', 'usage': 'Card titles and settings row labels.'},
 ]},
 {'name': 'Text', 'family': 'sans', 'styles': [
   {'name': 'type-lead', 'fontSize': '15px', 'lineHeight': '22px', 'fontWeight': 400, 'letterSpacing': '-0.006em', 'sample': 'Claim a device with a code or from the CLI.', 'usage': 'Empty-state copy, the command menu input (16px there), a sheet\'s opening line.'},
   {'name': 'type-body', 'fontSize': '14px', 'lineHeight': '22px', 'fontWeight': 400, 'letterSpacing': '-0.006em', 'sample': 'Lights report every 30 seconds while on mains power.', 'usage': 'Reading text: page descriptions, field hints and errors, list rows, toasts.'},
   {'name': 'type-ui', 'fontSize': '13.5px', 'lineHeight': '21px', 'fontWeight': 400, 'letterSpacing': '-0.006em', 'sample': 'Search or run…', 'usage': 'The base size: buttons, nav rows, breadcrumbs, menu items, table cells.'},
   {'name': 'type-small', 'fontSize': '13px', 'lineHeight': '20px', 'fontWeight': 400, 'letterSpacing': '-0.003em', 'sample': 'Last seen 2 minutes ago', 'usage': 'Meta and secondary lines: card descriptions, small buttons, tabs.'},
   {'name': 'type-caption', 'fontSize': '12.5px', 'lineHeight': '18px', 'fontWeight': 400, 'letterSpacing': '0', 'sample': 'Updated 14:02 · every 30 s', 'usage': 'Column headings, chart notes, the Ask Floor button.'},
 ]},
 {'name': 'Labels', 'family': 'sans', 'styles': [
   {'name': 'type-label', 'fontSize': '12px', 'lineHeight': '16px', 'fontWeight': 500, 'letterSpacing': '0', 'sample': 'Online', 'usage': 'Badges, environment pills, command menu group names, stat labels.'},
   {'name': 'type-overline', 'fontSize': '11.5px', 'lineHeight': '16px', 'fontWeight': 500, 'letterSpacing': '0.025em', 'sample': 'TEAMS', 'usage': 'A group label above a list, set in capitals, in `faint`.'},
   {'name': 'type-kbd', 'fontSize': '11px', 'lineHeight': '16px', 'fontWeight': 500, 'letterSpacing': '0', 'sample': '⌘ K', 'usage': 'Keyboard keys and nav counts.'},
 ]},
 {'name': 'Code', 'family': 'mono', 'styles': [
   {'name': 'type-mono', 'fontSize': '13px', 'lineHeight': '20px', 'fontWeight': 400, 'letterSpacing': '0', 'sample': 'sl-gw-0141 · 10.20.4.17', 'usage': 'IDs, hashes, hostnames, terminal and log lines, field values that are code.'},
   {'name': 'type-mono-small', 'fontSize': '12.5px', 'lineHeight': '19px', 'fontWeight': 400, 'letterSpacing': '0', 'sample': 'floor devices connect sl-gw-0141', 'usage': 'Code blocks and inline code.'},
   {'name': 'type-code-large', 'fontSize': '28px', 'lineHeight': '34px', 'fontWeight': 500, 'letterSpacing': '0.14em', 'sample': 'K7Q-4MX', 'usage': 'A claim or pairing code someone reads aloud or types on a device.'},
 ]},
]

SPACING = [
 ('space-0_5', '2px', 'Between a label and its value in a tight stack; segmented control inset.'),
 ('space-1', '4px', 'Inside menus and lists (their padding); icon-to-chevron.'),
 ('space-1_5', '6px', 'Label to field; badge dot to text; between nav rows.'),
 ('space-2', '8px', 'The shell: gap between sidebar, panes and the window edge; button icon gap.'),
 ('space-2_5', '10px', 'Nav row icon to label; card header vertical padding; dialog footer button gap.'),
 ('space-3', '12px', 'Gap between controls in a toolbar; table cell horizontal padding.'),
 ('space-4', '16px', 'Card padding; table edge padding; gap between related cards.'),
 ('space-5', '20px', 'Pane header left padding; dialog body gap.'),
 ('space-6', '24px', 'Gap between page sections; dialog and sheet padding.'),
 ('space-7', '28px', 'Page top padding inside the pane.'),
 ('space-8', '32px', 'Page side padding inside the pane.'),
 ('space-10', '40px', 'Empty-state padding.'),
 ('space-14', '56px', 'Page bottom padding.'),
]
RADIUS = [
 ('radius-xs', '5px', 'Keyboard keys, checkboxes, nav counts\' icon buttons.'),
 ('radius-sm', '6px', 'Inline code, tooltips, skeleton bars.'),
 ('radius-md', '8px', 'Inputs, selects, menu items, nav rows (7px in code, see Sidebar).'),
 ('radius-lg', '10px', 'Menus, select lists, the project pill, the sidebar search.'),
 ('radius-xl', '12px', 'Panes, cards, popovers, toasts.'),
 ('radius-2xl', '14px', 'Dialogs, the command menu, the phone bottom sheet.'),
 ('radius-full', '9999px', 'Pills: buttons, badges, tabs, segmented controls, switches, dots.'),
]
SIZE = [
 ('control-sm', '30px', 'Small buttons, pill tabs, the project pill, team button.'),
 ('control-md', '36px', 'Default buttons, inputs and selects.'),
 ('control-lg', '40px', 'Large buttons; phone bar buttons (44px touch target with their gap).'),
 ('icon-button', '32px', 'Icon-only buttons.'),
 ('nav-row', '30px', 'A sidebar row.'),
 ('pane-header', '48px', 'The bar across the top of a pane.'),
 ('sidebar', '236px', 'The sidebar\'s width.'),
 ('list-pane', '400px', 'The list pane beside a detail pane (devices).'),
 ('assistant', '360px', 'The Ask Floor column on wide screens.'),
 ('page-max', '1320px', 'The widest the page grows inside its pane.'),
 ('icon-sm', '14px', 'Icons inside small controls and chevrons.'),
 ('icon-md', '16px', 'Icons in buttons, menus and inputs.'),
 ('icon-nav', '15px', 'Sidebar icons, stroke 1.75.'),
]
SHADOW = [
 ('float-shadow', {'dark': '0 0 0 1px rgba(0, 0, 0, 0.35), 0 24px 60px -18px rgba(0, 0, 0, 0.75)',
                   'light': '0 0 0 1px rgba(16, 18, 24, 0.06), 0 18px 50px -16px rgba(16, 18, 24, 0.22)'},
  'Everything that floats: menus, select lists, popovers, dialogs, sheets, toasts, the command menu.'),
 ('primary-highlight', 'inset 0 1px 0 rgba(255, 255, 255, 0.18)', 'The lit top edge of a primary button.'),
 ('pane-highlight', 'inset 0 1px 0 rgba(255, 255, 255, 0.02)', 'The faint top edge of a pane on Graphite.'),
]

FONTS = [
 ('Inter Variable', 'inter-latin-wght-normal.woff2', 'U+0000-00FF, U+0131, U+0152-0153, U+02BB-02BC, U+02C6, U+02DA, U+02DC, U+0304, U+0308, U+0329, U+2000-206F, U+20AC, U+2122, U+2191, U+2193, U+2212, U+2215, U+FEFF, U+FFFD'),
 ('Inter Variable', 'inter-latin-ext-wght-normal.woff2', 'U+0100-02BA, U+02BD-02C5, U+02C7-02CC, U+02CE-02D7, U+02DD-02FF, U+0304, U+0308, U+0329, U+1D00-1DBF, U+1E00-1E9F, U+1EF2-1EFF, U+2020, U+20A0-20AB, U+20AD-20C0, U+2113, U+2C60-2C7F, U+A720-A7FF'),
 ('Geist Mono Variable', 'geist-mono-latin-wght-normal.woff2', 'U+0000-00FF, U+0131, U+0152-0153, U+02BB-02BC, U+02C6, U+02DA, U+02DC, U+0304, U+0308, U+0329, U+2000-206F, U+20AC, U+2122, U+2191, U+2193, U+2212, U+2215, U+FEFF, U+FFFD'),
 ('Geist Mono Variable', 'geist-mono-latin-ext-wght-normal.woff2', 'U+0100-02BA, U+02BD-02C5, U+02C7-02CC, U+02CE-02D7, U+02DD-02FF, U+0304, U+0308, U+0329, U+1D00-1DBF, U+1E00-1E9F, U+1EF2-1EFF, U+2020, U+20A0-20AB, U+20AD-20C0, U+2113, U+2C60-2C7F, U+A720-A7FF'),
]
FAMILIES = {'sans': '"Inter Variable", "Inter", system-ui, sans-serif',
            'mono': '"Geist Mono Variable", "Geist Mono", ui-monospace, monospace'}

def tokens_json(sha, date):
    color_tokens = [{'name': n, 'value': {'dark': d, 'light': l}, 'usage': u} for n, d, l, u in COLORS]
    color_tokens += [{'name': n, 'value': v, 'usage': u} for n, v, u in LOGO_COLORS]
    color_tokens += [{'name': f'project-{k}', 'value': v, 'usage': f'{label}: a project colour (lib/colors.ts), for its dot, tile and band. White text on it only where it reaches 4.5:1; the band deepens it first.'} for k, v, label in PROJECT_COLORS]
    fonts = []
    for fam, file, rng in FONTS:
        f = {'family': fam, 'file': f'fonts/{file}', 'weight': '100 900', 'style': 'normal', 'unicodeRange': rng}
        if fam.startswith('Inter'):
            f['features'] = '"cv11" 1, "ss01" 1'
        fonts.append(f)
    return {
      'name': 'Floor', 'version': 1,
      'color': {'themes': [{'id': 'dark', 'name': 'Graphite (dark)'}, {'id': 'light', 'name': 'Porcelain (light)'}], 'tokens': color_tokens},
      'type': {'fonts': fonts, 'families': FAMILIES, 'groups': TYPE_GROUPS},
      'spacing': {'tokens': [{'name': n, 'value': v, 'usage': u} for n, v, u in SPACING]},
      'radius': {'tokens': [{'name': n, 'value': v, 'usage': u} for n, v, u in RADIUS]},
      'shadow': {'tokens': [{'name': n, 'value': v, 'usage': u} for n, v, u in SHADOW]},
      'size': {'note': 'Fixed sizes of controls and the shell, as the console sets them.', 'tokens': [{'name': n, 'value': v, 'usage': u} for n, v, u in SIZE]},
      'meta': {'source': 'github', 'repo': 'alihussnainrb/floor', 'ref': f'main@{sha}', 'package': 'console',
               'paths': {'tokens': ['console/src/index.css', 'console/src/lib/colors.ts'],
                         'fonts': ['console/node_modules/@fontsource-variable/inter', 'console/node_modules/@fontsource-variable/geist-mono'],
                         'assets': ['console/src/components/brand/logo-paths.ts', 'console/src/components/brand/FloorLogo.tsx', 'lucide-react 1.67.0 (console dependency)'],
                         'docs': ['console/src/index.css comments', 'console/src/components/ui/*.tsx', 'console/src/components/layout/*.tsx']},
               'components': {'Button': 'console/src/components/ui/button.tsx', 'Badge': 'console/src/components/ui/badge.tsx',
                              'Input': 'console/src/components/ui/input.tsx', 'Select': 'console/src/components/ui/select.tsx',
                              'Checkbox': 'console/src/components/ui/checkbox.tsx', 'RadioGroup': 'console/src/components/ui/radio-group.tsx',
                              'Switch': 'console/src/components/ui/switch.tsx', 'Tabs': 'console/src/components/ui/tabs.tsx',
                              'ToggleGroup': 'console/src/components/ui/toggle-group.tsx', 'Card': 'console/src/components/ui/card.tsx',
                              'Table': 'console/src/components/ui/table.tsx', 'Alert': 'console/src/components/ui/alert.tsx',
                              'Dialog': 'console/src/components/ui/dialog.tsx', 'DropdownMenu': 'console/src/components/ui/dropdown-menu.tsx',
                              'Popover': 'console/src/components/ui/popover.tsx', 'Toast': 'console/src/components/ui/toast.tsx',
                              'Sidebar': 'console/src/components/layout/Sidebar.tsx', 'PaneHeader': 'console/src/components/layout/Sidebar.tsx',
                              'PageHeader': 'console/src/components/layout/PageHeader.tsx', 'CommandPalette': 'console/src/components/layout/CommandPalette.tsx',
                              'SectionTabs': 'console/src/components/layout/SectionTabs.tsx'},
               'synced': date},
    }

# ---- tokens.css, laid out as the Design System type compiles it ----
def css_escape(name):
    return name.replace('.', '\\.')

def tokens_css(tj, title='Floor'):
    first = tj['color']['themes'][0]['id']
    out = [f'/* {title} — generated from tokens.json */']
    def val(v, theme):
        if isinstance(v, str): return v
        return v.get(theme, v.get(first))
    lines = []
    for t in tj['color']['tokens']:
        lines.append(f'  --{css_escape(t["name"])}: {val(t["value"], first)};')
    for t in tj['shadow']['tokens']:
        lines.append(f'  --{css_escape(t["name"])}: {val(t["value"], first)};')
    out.append(f':root, [data-theme="{first}"] {{\n' + '\n'.join(lines) + '\n  color-scheme: dark;\n}')
    for th in tj['color']['themes'][1:]:
        tid = th['id']
        lines = []
        for t in tj['color']['tokens']:
            if isinstance(t['value'], dict) and tid in t['value'] and t['value'][tid] != t['value'].get(first):
                lines.append(f'  --{css_escape(t["name"])}: {t["value"][tid]};')
        for t in tj['shadow']['tokens']:
            if isinstance(t['value'], dict) and tid in t['value']:
                lines.append(f'  --{css_escape(t["name"])}: {t["value"][tid]};')
        out.append(f'[data-theme="{tid}"] {{\n' + '\n'.join(lines) + '\n  color-scheme: light;\n}')
    lines = []
    for fam in ('spacing', 'radius', 'size'):
        for t in tj[fam]['tokens']:
            lines.append(f'  --{css_escape(t["name"])}: {t["value"]};')
    for k, v in tj['type']['families'].items():
        lines.append(f'  --font-{k}: {v};')
    out.append(':root {\n' + '\n'.join(lines) + '\n}')
    for g in tj['type']['groups']:
        for s in g['styles']:
            fam = s.get('family', g['family'])
            decl = [f'font-family: var(--font-{fam})', f'font-size: {s["fontSize"]}', f'line-height: {s["lineHeight"]}',
                    f'font-weight: {s["fontWeight"]}', f'letter-spacing: {s["letterSpacing"]}']
            if s['name'] == 'type-overline':
                decl.append('text-transform: uppercase')
            out.append(f'.{s["name"]} {{ ' + '; '.join(decl) + '; }')
    for f in tj['type']['fonts']:
        decl = [f'font-family: "{f["family"]}"', f'src: url("{f["file"]}") format("woff2")', f'font-weight: {f["weight"]}',
                f'font-style: {f["style"]}', 'font-display: swap']
        if f.get('features'): decl.append(f'font-feature-settings: {f["features"]}')
        if f.get('unicodeRange'): decl.append(f'unicode-range: {f["unicodeRange"]}')
        out.append('@font-face { ' + '; '.join(decl) + '; }')
    return '\n'.join(out) + '\n'

# ---- contrast ----
def _rgba(s):
    s = s.strip()
    if s.startswith('#'):
        h = s[1:]
        if len(h) == 3: h = ''.join(c*2 for c in h)
        return (int(h[0:2],16), int(h[2:4],16), int(h[4:6],16), 1.0)
    m = re.match(r'rgba?\(([^)]*)\)', s)
    p = [float(x) for x in m.group(1).replace(' ', '').split(',')]
    return (p[0], p[1], p[2], p[3] if len(p) > 3 else 1.0)

def over(fg, bg):
    r, g, b, a = _rgba(fg); R, G, B, _ = _rgba(bg) if isinstance(bg, str) else bg
    return (r*a + R*(1-a), g*a + G*(1-a), b*a + B*(1-a), 1.0)

def lum(c):
    def ch(v):
        v = v/255
        return v/12.92 if v <= 0.03928 else ((v+0.055)/1.055)**2.4
    r, g, b = c[:3]
    return 0.2126*ch(r) + 0.7152*ch(g) + 0.0722*ch(b)

def contrast(fg, bg, base=None):
    bgc = over(bg, base) if base else _rgba(bg)
    fgc = over(fg, bgc)
    a, b = lum(fgc), lum(bgc)
    return (max(a, b) + 0.05) / (min(a, b) + 0.05)
