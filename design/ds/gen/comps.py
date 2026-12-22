"""Component cards: guidelines (README.md) and static previews (preview.html)."""
from fl import icon as I, mark, lockup, PROJECT_COLORS

PV_STYLE = """<style>
body{margin:0;background:var(--card)}
.pv{display:flex;flex-direction:column;gap:18px;padding:20px 22px}
.pv-row{display:flex;flex-wrap:wrap;align-items:center;gap:12px}
.pv-cap{font-size:12px;line-height:16px;font-weight:500;color:var(--faint);min-width:92px}
.pv-grid{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:16px}
.pv-ground{padding:16px;border-radius:12px;background:var(--background)}
</style>"""

def preview(title, group, height, body, width=None, ground=False):
    w = f' width={width}' if width else ''
    bg = ' style="background:var(--background)"' if ground else ''
    return (f'<!-- @dsCard group="{group}" height={height}{w} -->\n<!doctype html>\n<html lang="en">\n<head>\n<meta charset="utf-8">\n'
            f'<title>{title} — preview</title>\n{PV_STYLE}\n</head>\n<body class="fl"{bg}>\n<div class="pv">\n{body}\n</div>\n</body>\n</html>\n')

def row(cap, inner):
    return f'<div class="pv-row"><span class="pv-cap">{cap}</span>{inner}</div>'

C = []  # (name, group, height, readme, body, opts)

# ---------------- Actions ----------------
C.append(('Button', 'Actions', 300, """# Button

A pill-shaped button: primary fills Floor green for the one thing a view is for; everything else is secondary or ghost.

**Use**
- `fl-btn fl-btn--primary` at most once per view (New release, Connect, Save changes). Two primaries means one of them is secondary.
- `fl-btn--secondary` for the other actions in a header or form; `fl-btn--ghost` in toolbars, table rows and dense places.
- `fl-btn--danger` only in the confirmation of an action that cannot be undone; the button that opens that confirmation is `fl-btn--danger-outline`.
- Sizes: default 36px (`control-md`), `fl-btn--sm` 30px in toolbars and cards, `fl-btn--lg` 40px on full pages such as New project; `fl-btn--icon` is 32px and needs `aria-label`.

**You supply** a `<button type="button">` (or an `<a href>` styled the same when it navigates), a label of one to three words, verb first, sentence case, and an optional 16px lucide icon before the label (`aria-hidden="true"`).

**States**: hover (`is-hover` in a still), keyboard focus (2px `ring`, 2px offset; `is-focus`), pressed (`is-pressed`), disabled (50%, `disabled`), busy (`aria-busy="true"` with a `fl-spinner` in place of the icon and the label kept, e.g. "Deploying").

In the console: `<Button variant="primary|secondary|ghost|danger|danger-outline" size="default|sm|lg|icon">` (console/src/components/ui/button.tsx). A danger button carries "This can't be undone." for the assistant.

Don't: put two primaries side by side, use danger red for a reversible action, or drop the label to save space when there is room for it.
""", '\n'.join([
 row('Variants', f'<button type="button" class="fl-btn fl-btn--primary">{I("rocket")}New release</button>'
     '<button type="button" class="fl-btn fl-btn--secondary">Open map</button>'
     '<button type="button" class="fl-btn fl-btn--ghost">Cancel</button>'
     '<button type="button" class="fl-btn fl-btn--danger-outline">Delete project</button>'
     '<button type="button" class="fl-btn fl-btn--danger">Delete Street Lights</button>'),
 row('Sizes', '<button type="button" class="fl-btn fl-btn--primary fl-btn--sm">Small</button>'
     '<button type="button" class="fl-btn fl-btn--primary">Default</button>'
     '<button type="button" class="fl-btn fl-btn--primary fl-btn--lg">Create project</button>'
     f'<button type="button" class="fl-btn fl-btn--secondary fl-btn--icon" aria-label="Copy">{I("copy")}</button>'
     f'<button type="button" class="fl-btn fl-btn--ghost fl-btn--icon" aria-label="More">{I("ellipsis")}</button>'),
 row('Primary states', '<button type="button" class="fl-btn fl-btn--primary">Rest</button>'
     '<button type="button" class="fl-btn fl-btn--primary is-hover">Hover</button>'
     '<button type="button" class="fl-btn fl-btn--primary is-focus">Focus</button>'
     '<button type="button" class="fl-btn fl-btn--primary" aria-busy="true"><span class="fl-spinner" aria-hidden="true"></span>Deploying</button>'
     '<button type="button" class="fl-btn fl-btn--primary" disabled>Disabled</button>'),
 row('Secondary states', '<button type="button" class="fl-btn fl-btn--secondary">Rest</button>'
     '<button type="button" class="fl-btn fl-btn--secondary is-hover">Hover</button>'
     '<button type="button" class="fl-btn fl-btn--secondary is-focus">Focus</button>'
     '<button type="button" class="fl-btn fl-btn--secondary" disabled>Disabled</button>'),
])))

C.append(('Kbd', 'Actions', 104, """# Kbd

A keyboard key shown beside the action it runs: ⌘ K on the search button, ↵ and Esc in the command menu, G then D in menus.

Use one `fl-kbd` per key inside `fl-keys`; show ⌘ on a Mac and Ctrl elsewhere. Keys are 11px medium `subtle` on `active`, `radius-xs`. Never use them as decoration, and never for a shortcut that does not exist.
""", '\n'.join([
 row('Keys', '<span class="fl-keys"><kbd class="fl-kbd">⌘</kbd><kbd class="fl-kbd">K</kbd></span>'
     '<span class="fl-keys"><kbd class="fl-kbd">G</kbd><kbd class="fl-kbd">D</kbd></span>'
     '<kbd class="fl-kbd">Esc</kbd><kbd class="fl-kbd fl-kbd--md">↵</kbd><kbd class="fl-kbd">/</kbd>'),
])))

# ---------------- Forms ----------------
C.append(('Input', 'Forms', 330, """# Input

A text field with its label above and a hint or error below; the field is a touch lighter than the pane (`field`) with an `input` border.

**Use** `fl-field` holding a `<label class="fl-label" for>` , the `<input class="fl-input">` and one `fl-hint` or `fl-error` (`role="alert"`). Mark optional fields in the label ("optional" in `fl-label__opt`) rather than required ones. Put a leading icon in `fl-inputwrap` (search), a unit in `fl-affix`, and code values in `fl-input--mono`.

**States**: hover darkens the border; focus swaps it for `ring` and adds a 3px wash; `aria-invalid="true"` turns it `destructive` and the message below says what to fix; `disabled` at 60%; `readonly` sits on `inner`.

`fl-textarea` is monospace 13px, 96px tall at least, for configuration and code.

In the console: `<Field label hint error>` around `<Input>` / `<Textarea>` (console/src/components/ui/input.tsx).

Note: the field border is soft (about 1.3:1 on `card` in both themes); the fill, the label and the 5.8:1 focus ring carry it. Don't use placeholder text as the label.
""", '\n'.join([
 '<div class="pv-grid">',
 f'<div class="fl-field"><label class="fl-label" for="pv-a">Project name</label><input class="fl-input" id="pv-a" value="Street Lights"><p class="fl-hint">Shown in the sidebar and on invites.</p></div>',
 f'<div class="fl-field"><label class="fl-label" for="pv-b">Search devices</label><div class="fl-inputwrap">{I("search")}<input class="fl-input is-focus" id="pv-b" placeholder="Name, ID or tag" type="search"><kbd class="fl-kbd">/</kbd></div><p class="fl-hint">Focused.</p></div>',
 f'<div class="fl-field"><label class="fl-label" for="pv-c">Root directory</label><input class="fl-input fl-input--mono" id="pv-c" value="apps/api" aria-invalid="true"><p class="fl-error" role="alert">There\'s no floor.toml in apps/api.</p></div>',
 f'<div class="fl-field"><label class="fl-label" for="pv-d">Report every <span class="fl-label__opt">optional</span></label><div class="fl-inputwrap fl-inputwrap--affix"><input class="fl-input" id="pv-d" value="30"><span class="fl-affix">seconds</span></div><p class="fl-hint">Devices on battery report half as often.</p></div>',
 f'<div class="fl-field"><label class="fl-label" for="pv-e">Project ID</label><input class="fl-input fl-input--mono" id="pv-e" value="prj_7f3k2m9q" readonly></div>',
 f'<div class="fl-field"><label class="fl-label" for="pv-f">Region</label><input class="fl-input" id="pv-f" value="Lahore (lhr-1)" disabled></div>',
 '</div>',
])))

C.append(('Select', 'Forms', 300, """# Select

A designed dropdown for picking one of a short list (environments, roles, regions); its list floats on `popover` with `float-shadow`.

**Use** when there are 3 to 15 choices; fewer is a segmented control or radios, more needs search (the command menu or a filtered list). The trigger is `fl-select` (36px, like an input), the open list `fl-listbox` with `fl-option` rows; the chosen row is `aria-selected="true"` with a `brand` check. An empty choice ("None", "All") is a real option, not a missing value.

In the console: `<Select value onValueChange options placeholder>` (console/src/components/ui/select.tsx).
""", '\n'.join([
 '<div class="pv-grid">',
 f'<div class="fl-field"><label class="fl-label" id="pv-s1">Environment</label><button type="button" class="fl-select" aria-labelledby="pv-s1"><span class="fl-select__value"><span class="fl-dot fl-dot--online"></span>Production</span>{I("chevron-down")}</button></div>',
 f'<div class="fl-field"><label class="fl-label" id="pv-s2">Role</label><button type="button" class="fl-select is-open" aria-labelledby="pv-s2" aria-expanded="true"><span class="fl-select__value">Developer</span>{I("chevron-down")}</button>'
 '<div class="fl-listbox" role="listbox" aria-labelledby="pv-s2">'
 f'<div class="fl-option" role="option" aria-selected="false">Owner</div><div class="fl-option" role="option" aria-selected="false">Admin</div>'
 f'<div class="fl-option is-highlighted" role="option" aria-selected="true">Developer{I("check", cls="fl-option__check")}</div>'
 '<div class="fl-option" role="option" aria-selected="false">Viewer</div><div class="fl-option" role="option" aria-disabled="true">Billing (Pro plan)</div></div></div>',
 '</div>',
])))

C.append(('Checkbox', 'Forms', 210, """# Checkbox

An 18px square with `radius-xs` that fills `primary` when checked; for independent yes/no choices in a list or form.

Wrap it in `<label class="fl-check">` with a `fl-check__label` and an optional `fl-check__hint`, so the whole row toggles it. Use a switch instead when the change applies at once (no Save). In tables, a header checkbox shows `indeterminate` when some rows are picked.

In the console: `<Checkbox>` paired with a `<label htmlFor>` (console/src/components/ui/checkbox.tsx).
""", '\n'.join([
 row('States', '<input class="fl-checkbox" type="checkbox" aria-label="Off"><input class="fl-checkbox is-hover" type="checkbox" aria-label="Hover"><input class="fl-checkbox" type="checkbox" checked aria-label="On"><input class="fl-checkbox is-focus" type="checkbox" checked aria-label="Focus"><input class="fl-checkbox" type="checkbox" disabled aria-label="Disabled">'),
 '<label class="fl-check"><input class="fl-checkbox" type="checkbox" checked><span class="fl-check__text"><span class="fl-check__label">Open a pull request with floor.toml</span><span class="fl-check__hint">Floor writes what you changed here back to the repository.</span></span></label>',
 '<label class="fl-check"><input class="fl-checkbox" type="checkbox"><span class="fl-check__text"><span class="fl-check__label">Record sessions</span><span class="fl-check__hint">Terminal sessions are kept in the audit log for 30 days.</span></span></label>',
])))

C.append(('RadioGroup', 'Forms', 200, """# RadioGroup

One choice from two to five options that people should compare before they pick (where to start a project, how a release rolls out).

Each option is a `<label class="fl-check">` with a `fl-radio` and a label plus hint; the group is a `<fieldset>` with a `<legend>`. More than five options is a Select.

In the console: `<RadioGroup>` and `<RadioGroupItem>` (console/src/components/ui/radio-group.tsx).
""", '\n'.join([
 '<fieldset style="border:0;margin:0;padding:0;display:flex;flex-direction:column;gap:12px"><legend class="fl-label" style="margin-bottom:12px">Roll out</legend>',
 '<label class="fl-check"><input class="fl-radio" type="radio" name="pv-r" checked><span class="fl-check__text"><span class="fl-check__label">In waves</span><span class="fl-check__hint">5% first, then 25%, then everyone, stopping if errors rise.</span></span></label>',
 '<label class="fl-check"><input class="fl-radio" type="radio" name="pv-r"><span class="fl-check__text"><span class="fl-check__label">All at once</span><span class="fl-check__hint">Every device updates within the hour.</span></span></label>',
 '</fieldset>',
])))

C.append(('Switch', 'Forms', 150, """# Switch

A 38 × 22 track that turns `primary` when on; for settings that take effect immediately, with no Save button.

Put it at the right of a settings row (`fl-setting__control`) with the label on the left, or after a label in a toolbar. Give the input `role="switch"`. If the change needs confirming or saving, use a checkbox.

In the console: `<Switch>` (console/src/components/ui/switch.tsx).
""", '\n'.join([
 row('States', '<input class="fl-switch" type="checkbox" role="switch" aria-label="Off"><input class="fl-switch" type="checkbox" role="switch" checked aria-label="On"><input class="fl-switch is-focus" type="checkbox" role="switch" checked aria-label="Focus"><input class="fl-switch" type="checkbox" role="switch" disabled aria-label="Disabled">'),
 '<div class="fl-card"><div class="fl-setting"><div class="fl-setting__text"><span class="fl-setting__label">Auto-approve new devices</span><span class="fl-setting__desc">Devices that claim with this code join without a review.</span></div><div class="fl-setting__control"><input class="fl-switch" type="checkbox" role="switch" checked aria-label="Auto-approve new devices"></div></div></div>',
])))

C.append(('SegmentedControl', 'Forms', 120, """# SegmentedControl

A pill row of two to five mutually exclusive views or filters, with the pick raised on `active` (the console's `ToggleGroup variant="segment"`).

Use for filters that change the list in place (All, Online, Offline) and view switches (24 h, 7 d, 30 d). Counts sit inside the segment in `fl-num`. Each segment is a `<button aria-pressed>`.
""", '\n'.join([
 row('Filter', '<div class="fl-segmented" role="group" aria-label="Status"><button type="button" class="fl-segment" aria-pressed="true">All <span class="fl-num">312</span></button><button type="button" class="fl-segment" aria-pressed="false">Online <span class="fl-num">298</span></button><button type="button" class="fl-segment" aria-pressed="false">Offline <span class="fl-num">9</span></button><button type="button" class="fl-segment" aria-pressed="false">Waiting <span class="fl-num">5</span></button></div>'),
 row('Range', '<div class="fl-segmented" role="group" aria-label="Range"><button type="button" class="fl-segment" aria-pressed="false">1 h</button><button type="button" class="fl-segment" aria-pressed="true">24 h</button><button type="button" class="fl-segment" aria-pressed="false">7 d</button><button type="button" class="fl-segment" aria-pressed="false">30 d</button></div>'),
])))

# ---------------- Navigation ----------------
def side_html():
    return (f'<aside class="fl-side" aria-label="Street Lights" style="height:620px">'
      f'<div class="fl-side__top"><a class="fl-side__home" href="#" aria-label="Floor, all projects">{mark(18)}</a><span class="fl-side__slash" aria-hidden="true">/</span>'
      f'<button type="button" class="fl-team"><span class="fl-team-tile" aria-hidden="true">Y</span><span>Yarrel</span><span class="fl-team__plan">Pro</span>{I("chevrons-up-down")}</button></div>'
      f'<button type="button" class="fl-side__search">{I("search")}<span>Search or run…</span><span class="fl-keys" aria-hidden="true"><kbd class="fl-kbd">⌘</kbd><kbd class="fl-kbd">K</kbd></span></button>'
      '<nav class="fl-nav" aria-label="Street Lights">'
      f'<a class="fl-nav__row" href="#">{I("house", 15)}<span>Home</span></a>'
      f'<a class="fl-nav__row is-open" href="#">{I("cpu", 15)}<span>Fleet</span>{I("chevron-right", 14, cls="fl-nav__chev")}</a>'
      '<div class="fl-nav__sub">'
      '<a class="fl-nav__row" href="#" aria-current="page"><span>Devices</span><span class="fl-nav__count">5<span class="fl-sr">, waiting for approval</span></span></a>'
      '<a class="fl-nav__row" href="#"><span>Map</span></a><a class="fl-nav__row" href="#"><span>Releases</span></a><a class="fl-nav__row" href="#"><span>Cameras</span></a></div>'
      f'<a class="fl-nav__row" href="#">{I("code", 15)}<span>Code</span></a>'
      f'<a class="fl-nav__row" href="#">{I("database", 15)}<span>Data</span></a>'
      f'<a class="fl-nav__row" href="#">{I("key-round", 15)}<span>Auth</span></a>'
      f'<a class="fl-nav__row" href="#">{I("activity", 15)}<span>Watch</span><span class="fl-nav__count">2<span class="fl-sr">, open alerts</span></span></a>'
      f'<a class="fl-nav__row" href="#">{I("sliders-horizontal", 15)}<span>Settings</span></a>'
      '</nav>'
      '<div class="fl-side__foot">'
      f'<button type="button" class="fl-nav__row">{I("sparkle", 15)}<span>Ask Floor</span></button>'
      f'<a class="fl-nav__row" href="#">{I("book-open", 15)}<span>Docs</span>{I("arrow-up-right", 14, style="color:var(--faint)")}</a>'
      '<div class="fl-envcard"><div class="fl-envcard__row"><span class="fl-dot fl-dot--online" aria-hidden="true"></span><span style="flex:1">Production</span>'
      f'{I("chevrons-up-down", 14, style="color:var(--faint)")}</div><div class="fl-envcard__meta">298 online · 5 waiting · 9 offline</div>'
      '<div class="fl-envcard__strip" aria-hidden="true"><span></span><span></span><span></span><span></span><span></span><span></span><span class="is-waiting"></span><span class="is-offline"></span></div></div>'
      '<button type="button" class="fl-account"><span class="fl-avatar">A</span><span class="fl-account__name">Ali</span><span class="fl-account__meta">Owner</span></button>'
      '</div></aside>')

C.append(('Sidebar', 'Navigation', 660, """# Sidebar

The 236px column on the ground (`background`): Floor's mark and the team, the search-or-run button, the project's groups, then Ask Floor, Docs, the environment card and your account.

**Structure** (top to bottom): `fl-side__top` (mark links to all projects, then `fl-team` with the team tile, name, plan and a switch chevron); `fl-side__search` (brand-tinted, ⌘ K); `fl-nav` with one `fl-nav__row` per group (Home, Fleet, Code, Data, Auth, Messages, Watch, Settings), each with a 15px lucide icon at stroke 1.75; an open group shows its pages in `fl-nav__sub` on a 1px tree line; `fl-side__foot`.

**Rows** are 30px (`nav-row`), 7px corners, `subtle` text. Hover washes `muted`; the current page is `aria-current="page"` on `active`, medium weight, `ink`, and its group icon turns `brand`. Counts (`fl-nav__count`) are warnings only: devices waiting, alerts open; each has words for screen readers.

Below 1024px the same content opens as a 300px drawer from the phone bar. Never sticky, never 100vh in a design: the sidebar is as tall as its pane.

In the console: `SideNav`, `NavTree`, `TeamButton`, `EnvCard`, `AccountMenu` (console/src/components/layout/Sidebar.tsx).
""", f'<div class="pv-ground" style="padding:8px;width:260px">{side_html()}</div>', {'ground': True}))

C.append(('PaneHeader', 'Navigation', 170, """# PaneHeader

The 48px bar across the top of the page's pane: the project pill, then where you are (group › page), then the environment when it isn't production, then Ask Floor.

The `fl-project-pill` shows the project's colour square, name and a switch chevron; it opens the project switcher grouped by team. Breadcrumbs are `fl-crumbs` in `muted-foreground` with the last one `aria-current="page"` in `ink`. A non-production environment adds `fl-badge fl-badge--env` (warning wash, `warning-ink`). Beside a list pane (devices split) the header names only the open item.

In the console: `PaneHeader`, `ProjectPill` (console/src/components/layout/Sidebar.tsx).
""", '\n'.join([
 '<div class="fl-pane">',
 f'<div class="fl-panehead"><button type="button" class="fl-project-pill"><span class="fl-project-dot" style="background:#dc6803" aria-hidden="true">SL</span><span>Street Lights</span>{I("chevrons-up-down")}</button><span class="fl-side__slash" aria-hidden="true">/</span>'
 f'<nav class="fl-crumbs" aria-label="You are here"><span>Fleet</span>{I("chevron-right")}<span aria-current="page">Devices</span></nav><span style="flex:1"></span>'
 f'<button type="button" class="fl-ask">{I("sparkle")}Ask Floor</button></div>',
 '<div style="height:12px"></div></div>',
 '<div class="fl-pane">',
 f'<div class="fl-panehead"><button type="button" class="fl-project-pill"><span class="fl-project-dot" style="background:#dc6803" aria-hidden="true">SL</span><span>Street Lights</span>{I("chevrons-up-down")}</button><span class="fl-side__slash" aria-hidden="true">/</span>'
 f'<nav class="fl-crumbs" aria-label="You are here"><span>Code</span>{I("chevron-right")}<span aria-current="page">Deploys</span></nav><span style="flex:1"></span>'
 f'<span class="fl-badge fl-badge--env"><span class="fl-dot fl-dot--sm fl-dot--warning" aria-hidden="true"></span>Staging</span><button type="button" class="fl-ask">{I("sparkle")}Ask Floor</button></div>',
 '<div style="height:12px"></div></div>',
])))

C.append(('PageHeader', 'Navigation', 150, """# PageHeader

The page's title, one line of what it is for, and the page's actions on the right; it wraps under the title on narrow panes.

Title in `type-title-1` (24px, 600, -0.022em), description in 14px `muted-foreground`, at most 680px wide. Actions: secondary first, the one primary last. Every page has exactly one, and it names the browser tab ("Devices · Floor").

In the console: `<PageHeader title description actions leading>` (console/src/components/layout/PageHeader.tsx).
""", f'<div class="fl-pagehead"><div class="fl-pagehead__text"><h1 class="fl-pagehead__title">Devices</h1><p class="fl-pagehead__desc">312 street lights and gateways in Lahore and Karachi. They report every 30 seconds.</p></div><div class="fl-pagehead__actions"><button type="button" class="fl-btn fl-btn--secondary">{I("download")}Export</button><button type="button" class="fl-btn fl-btn--primary">{I("plus")}Add devices</button></div></div>'))

C.append(('Tabs', 'Navigation', 130, """# Tabs

Pill tabs that switch between the pages of a group or the parts of a detail view (Overview, Telemetry, Logs, Releases).

Each `fl-tab` is 30px with a hairline border; the current one is `aria-selected="true"` (or `aria-current="page"` when tabs are links) on `active` with a stronger border. A count sits after the label; a red count (`fl-tab__count--danger`) only for failures. Tabs wrap rather than scroll. Use a segmented control for filters inside one list.

In the console: `SectionTabs` (layout/SectionTabs.tsx) for page groups and `Tabs`/`TabsTrigger` (ui/tabs.tsx) inside pages.
""", '\n'.join([
 '<div class="fl-tabs" role="tablist" aria-label="Device"><button type="button" role="tab" class="fl-tab" aria-selected="true">Overview</button><button type="button" role="tab" class="fl-tab" aria-selected="false">Telemetry</button><button type="button" role="tab" class="fl-tab is-hover" aria-selected="false">Logs</button><button type="button" role="tab" class="fl-tab" aria-selected="false">Releases <span class="fl-tab__count">4</span></button><button type="button" role="tab" class="fl-tab" aria-selected="false">Crashes <span class="fl-tab__count--danger">2</span></button><button type="button" role="tab" class="fl-tab" aria-selected="false">Settings</button></div>',
])))

C.append(('CommandMenu', 'Navigation', 470, """# CommandMenu

⌘ K: one box to go anywhere or run an action, floating 12% down the window over a dimmed page.

The input is 16px with a `brand` caret; results come in groups (Go to, Actions, Devices, Deploys) with 12px `faint` group names; each row shows the label in `heading`, a hint after a middle dot in `muted-foreground` and, on the right, its shortcut. The highlighted row is `is-active`: an `accent` wash with an `accent-border` edge. The footer lists the keys (↑↓ to move, ↵ to open, Esc to close). It carries the brand glow (`float-shadow` plus a green bloom) — the only element that does.

In the console: `CommandPalette` (layout/CommandPalette.tsx); `G` then a letter jumps without opening it.
""", f'''<div class="fl-command" role="dialog" aria-label="Search or run" style="width:100%;max-width:none">
<div class="fl-command__input">{I("search", 18)}<input value="dep" aria-label="Search or run"><kbd class="fl-kbd">Esc</kbd></div>
<div class="fl-command__list" role="listbox">
<div class="fl-command__group">Go to</div>
<div class="fl-command__item is-active" role="option" aria-selected="true"><span class="fl-command__main">{I("rocket")}<span><span class="fl-command__label">Deploys</span><span class="fl-command__hint"> · Code</span></span></span><span class="fl-keys"><kbd class="fl-kbd">G</kbd><kbd class="fl-kbd">P</kbd></span></div>
<div class="fl-command__item" role="option" aria-selected="false"><span class="fl-command__main">{I("cpu")}<span><span class="fl-command__label">Devices</span><span class="fl-command__hint"> · Fleet</span></span></span><span class="fl-keys"><kbd class="fl-kbd">G</kbd><kbd class="fl-kbd">D</kbd></span></div>
<div class="fl-command__group">Actions</div>
<div class="fl-command__item" role="option" aria-selected="false"><span class="fl-command__main">{I("upload")}<span><span class="fl-command__label">Deploy api from main</span><span class="fl-command__hint"> · last deploy 2 h ago</span></span></span></div>
<div class="fl-command__item" role="option" aria-selected="false"><span class="fl-command__main">{I("rotate-ccw")}<span><span class="fl-command__label">Roll back api</span><span class="fl-command__hint"> · to 4e1c9a2</span></span></span></div>
</div>
<div class="fl-command__foot"><span><span class="fl-keys"><kbd class="fl-kbd">↑</kbd><kbd class="fl-kbd">↓</kbd></span>Move</span><span><kbd class="fl-kbd">↵</kbd>Open</span><span><kbd class="fl-kbd">Esc</kbd>Close</span><span style="margin-left:auto">{I("sparkle", 14)}Ask Floor with <kbd class="fl-kbd">Tab</kbd></span></div>
</div>'''))

# ---------------- Display ----------------
C.append(('Card', 'Display', 300, """# Card

A pane inside the page: `card` fill, a 1px `border`, `radius-xl` (12px). A card with a header gets a `divider` hairline under it; a table inside runs to the card's edges.

**Parts**: `fl-card__header` (48px min: `fl-card__title` 14px medium on the left, one small action or link on the right), `fl-card__body` (16px padding), and an optional `fl-card__footer` strip on `inner` for a summary line and one action.

Every card has a job: a number to watch, a list to act on, a setting to change. No decorative cards, no coloured left borders, no gradients; status colour goes on the dot, badge or number that carries the status, never on the card.

In the console: `<Card>`, `<CardHeader>`, `<CardTitle>`, `<CardDescription>`, `<CardContent>` (console/src/components/ui/card.tsx).
""", f'''<div class="pv-grid">
<section class="fl-card"><div class="fl-card__header"><h2 class="fl-card__title">Rollout</h2><a href="#" class="fl-btn fl-btn--ghost fl-btn--sm">View release</a></div>
<div class="fl-card__body" style="display:flex;flex-direction:column;gap:10px"><div style="display:flex;justify-content:space-between;align-items:baseline"><span class="type-heading" style="color:var(--heading)">v2.4.1 to street lights</span><span class="fl-num" style="color:var(--muted-foreground)">64%</span></div><div class="fl-progress"><span style="width:64%"></span></div><span style="color:var(--muted-foreground);font-size:13px">200 of 312 updated · 0 failed · next wave at 15:30</span></div>
<div class="fl-card__footer"><span>Stops by itself if errors rise above 2%</span><a href="#" style="color:var(--foreground);font-weight:500">Pause</a></div></section>
<section class="fl-card"><div class="fl-card__header"><div><h2 class="fl-card__title">Fleet health</h2><p class="fl-card__desc">Online devices, last 24 hours</p></div><span class="fl-badge fl-badge--success"><span class="fl-dot fl-dot--sm fl-dot--success"></span>Healthy</span></div>
<div class="fl-card__body"><div class="fl-stat__value">298<small>of 312</small></div></div></section>
</div>'''))

C.append(('StatTile', 'Display', 150, """# StatTile

One number to watch, with its label above and what changed below; four sit in a row at the top of a home page.

Label in 13px `muted-foreground` with an optional 14px icon; the value in `type-display` (28px) with tabular figures and its unit or total in 15px `muted-foreground`; the foot carries a delta (`fl-delta--up` / `--down`, always with an arrow and a sign) and the period. A tile that needs attention says so in its foot, not with a coloured border.

Intentional addition (round 6 polish): the console draws these inline on Home and Usage.
""", '''<div style="display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:12px">
<div class="fl-stat"><span class="fl-stat__label">Devices online</span><span class="fl-stat__value">298<small>/ 312</small></span><span class="fl-stat__foot"><span class="fl-delta fl-delta--up">↑ 3</span>since yesterday</span></div>
<div class="fl-stat"><span class="fl-stat__label">Messages today</span><span class="fl-stat__value">1.24M</span><span class="fl-stat__foot"><span class="fl-delta fl-delta--up">↑ 8.2%</span>vs last Monday</span></div>
<div class="fl-stat"><span class="fl-stat__label">Open alerts</span><span class="fl-stat__value">2</span><span class="fl-stat__foot"><span class="fl-dot fl-dot--warning fl-dot--sm"></span>Oldest 3 h ago</span></div>
</div>'''))

TABLE = '''<div class="fl-card"><div class="fl-table-wrap"><table class="fl-table">
<thead><tr><th scope="col" style="width:34%">Device</th><th scope="col" style="width:18%">Status</th><th scope="col" style="width:18%">Firmware</th><th scope="col" style="width:16%">Signal</th><th scope="col" style="width:14%" class="fl-right">Last seen</th></tr></thead>
<tbody>
<tr><td><div class="fl-cell"><span class="fl-cell__stack"><span class="fl-cell__title fl-mono">SL-GW-0141</span><span class="fl-cell__meta">Gateway · Gulberg III</span></span></div></td><td><span class="fl-status fl-status--offline"><span class="fl-dot fl-dot--offline"></span>Offline</span></td><td><span class="fl-mono">2.4.0</span></td><td><span class="fl-num">—</span></td><td class="fl-right"><span class="fl-num">3 h ago</span></td></tr>
<tr class="is-hover"><td><div class="fl-cell"><span class="fl-cell__stack"><span class="fl-cell__title fl-mono">SL-LT-2207</span><span class="fl-cell__meta">Light · Mall Road</span></span></div></td><td><span class="fl-status fl-status--online"><span class="fl-dot fl-dot--online"></span>Online</span></td><td><span class="fl-mono">2.4.1</span></td><td><span class="fl-num">−71 dBm</span></td><td class="fl-right"><span class="fl-num">12 s ago</span></td></tr>
<tr class="is-selected"><td><div class="fl-cell"><span class="fl-cell__stack"><span class="fl-cell__title fl-mono">SL-LT-2210</span><span class="fl-cell__meta">Light · Mall Road</span></span></div></td><td><span class="fl-status fl-status--updating"><span class="fl-dot fl-dot--updating"></span>Updating</span></td><td><span class="fl-mono">2.4.0 → 2.4.1</span></td><td><span class="fl-num">−68 dBm</span></td><td class="fl-right"><span class="fl-num">4 s ago</span></td></tr>
<tr><td><div class="fl-cell"><span class="fl-cell__stack"><span class="fl-cell__title fl-mono">SL-LT-3302</span><span class="fl-cell__meta">Light · Clifton</span></span></div></td><td><span class="fl-status fl-status--waiting"><span class="fl-dot fl-dot--waiting"></span>Waiting</span></td><td><span class="fl-mono">—</span></td><td><span class="fl-num">−80 dBm</span></td><td class="fl-right"><span class="fl-num">1 min ago</span></td></tr>
</tbody></table></div></div>'''

C.append(('Table', 'Display', 300, """# Table

Rows of records in a card, edge to edge: 36px header cells in 12.5px `muted-foreground`, 10px-tall cell padding, `divider` hairlines between rows, 16px at the outer edges.

Put the record's name first (`fl-cell__title`, with a `fl-cell__meta` line), status as a dot plus a word, numbers and times right-aligned in tabular figures, IDs in mono. Hover washes 2.5% `ink`; the open row is `is-selected` on `active`. Row actions live in a ghost icon button at the far right. A plain `<table>` with `<th scope="col">`; widths on the first row in %.

Tables never scroll sideways in the console: under their width they stack into one card per row, each cell labelled. On a canvas, give a wide table an overflow box (`fl-table-wrap`).

In the console: `<Table stackBelow>` with `TableHeader`, `TableRow`, `TableHead`, `TableCell` (console/src/components/ui/table.tsx).
""", TABLE))

C.append(('Badge', 'Display', 110, """# Badge

A short status or label in a pill: 12px medium, 1px border, the tone's wash behind it.

Tones: `success` (healthy, done), `warning` (waiting, degraded), `danger` (failed, offline), `info` (updating, new), `brand` (Floor features: Pro, Beta), `neutral` (counts, tags). One or two words; lead with a dot or 12px icon when the badge is a status. `fl-badge--env` is the environment pill in the pane header.

In the console: `<Badge tone>` (console/src/components/ui/badge.tsx).
""", row('Tones', '<span class="fl-badge fl-badge--success"><span class="fl-dot fl-dot--sm fl-dot--success"></span>Live</span><span class="fl-badge fl-badge--warning">Waiting</span><span class="fl-badge fl-badge--danger">Failed</span><span class="fl-badge fl-badge--info">Updating</span><span class="fl-badge fl-badge--brand">Pro</span><span class="fl-badge fl-badge--neutral">sl-gateway</span><span class="fl-badge fl-badge--env"><span class="fl-dot fl-dot--sm fl-dot--warning"></span>Staging</span>')))

C.append(('StatusDot', 'Display', 110, """# StatusDot

An 8px dot plus a word for a device's or service's state: Online (`success`), Waiting (`warning`), Offline (`destructive`), Updating (`info`), Unknown (`faint`).

Always pair the dot with its word, or put the word in the row's accessible name: green and red here differ mostly in hue (about the same lightness in Graphite), so colour alone does not tell them apart. `fl-dot--live` adds a soft ring for a live connection.
""", row('States', '<span class="fl-status fl-status--online"><span class="fl-dot fl-dot--online fl-dot--live"></span>Online</span><span class="fl-status fl-status--waiting"><span class="fl-dot fl-dot--waiting"></span>Waiting</span><span class="fl-status fl-status--offline"><span class="fl-dot fl-dot--offline"></span>Offline</span><span class="fl-status fl-status--updating"><span class="fl-dot fl-dot--updating"></span>Updating</span><span class="fl-status" style="color:var(--muted-foreground)"><span class="fl-dot"></span>Unknown</span>')))

C.append(('Progress', 'Display', 120, """# Progress

A 6px bar for a rollout, a quota or an upload: `brand` fill on a 9% `ink` track, fully rounded.

Always show the numbers beside it (200 of 312, 64%). Use `fl-progress--warning` past 80% of a limit and `--danger` when it is reached. Intentional addition: the console shows usage as plain numbers today.
""", '<div style="display:flex;flex-direction:column;gap:14px;max-width:420px"><div class="fl-progress"><span style="width:64%"></span></div><div class="fl-progress fl-progress--warning"><span style="width:86%"></span></div><div class="fl-progress fl-progress--danger"><span style="width:100%"></span></div></div>'))

C.append(('CodeBlock', 'Display', 140, """# CodeBlock

Commands and snippets people copy: `navy` (dark in both themes), white 12.5px Geist Mono, `radius-lg`, a copy button in the corner.

Show the command exactly as it runs, one per line, with `fl-c-dim` for comments and `fl-c-green` for the prompt. Inline code in text uses `fl-mono` on `muted` with `radius-sm`.
""", f'<pre class="fl-code"><span class="fl-c-dim"># Claim a light with the code on its label</span>\n<span class="fl-c-green">$</span> floor devices claim sl --code K7Q-4MX\n<span class="fl-c-green">$</span> floor devices connect sl-gw-0141<button type="button" class="fl-code__copy" aria-label="Copy">{I("copy")}</button></pre>'))

C.append(('Terminal', 'Display', 300, """# Terminal

A live shell or device console (Floor Connect): always dark, on `navy`'s near-black, with a bar that says what you are connected to, how long, that it is recorded, and how to end it.

The bar holds the device, the session time in tabular figures, `fl-rec` (Recording), and an End session button. The screen is 13px Geist Mono at 20px lines; colours are the Graphite status colours so they read the same in both themes. Never put the terminal on `card`, and never shrink it below 12 lines.

Intentional addition (round 8, Floor Connect).
""", f'''<div class="fl-terminal" style="height:260px">
<div class="fl-terminal__bar"><span class="fl-dot fl-dot--online fl-dot--live" aria-hidden="true"></span><strong>pi@sl-gw-0141</strong><span class="fl-num">00:12:31</span><span class="fl-rec">Recording</span><span style="flex:1"></span><button type="button" class="fl-btn fl-btn--ghost fl-btn--sm">End session</button></div>
<div class="fl-terminal__screen"><span class="t-green">pi@sl-gw-0141</span>:<span class="t-blue">~</span>$ systemctl status floor-agent
<span class="t-green">●</span> floor-agent.service - Floor device agent
     Active: <span class="t-green">active (running)</span> since Mon 09:14; 5h 2min ago
   Main PID: 812 (floor-agent)
<span class="t-green">pi@sl-gw-0141</span>:<span class="t-blue">~</span>$ <span class="t-cursor"></span></div>
</div>'''))

C.append(('Avatar', 'Display', 110, """# Avatar

Initials in a circle for people, the team tile for a team, and the project's colour square for a project.

`fl-avatar` (28px, 20px `--sm`) is two initials on `active`; `fl-team-tile` is the team's first letter on Floor's green tile; `fl-project-dot` is the project's own colour (the eight `project-*` tokens) with white initials, 18px in pills and switchers.
""", row('Kinds', '<span class="fl-avatar">AL</span><span class="fl-avatar fl-avatar--sm">SK</span><span class="fl-team-tile">Y</span>' + ''.join(f'<span class="fl-project-dot" style="background:{v}" title="{l}">{l[:2]}</span>' for k, v, l in PROJECT_COLORS))))

C.append(('KeyValue', 'Display', 170, """# KeyValue

Facts about one thing in two columns: the name in `muted-foreground`, the value in `heading`, 10px between rows.

Use in a detail view's right rail (a device's IP, firmware, uptime) and in deploy details. Values that are code (IDs, hashes, addresses) are `fl-mono`; long values truncate with the full text in `title`.
""", '<dl class="fl-kv" style="max-width:360px"><dt>Hardware ID</dt><dd class="fl-mono">SL-GW-0141</dd><dt>Type</dt><dd>sl-gateway</dd><dt>Firmware</dt><dd class="fl-mono">2.4.0</dd><dt>Address</dt><dd class="fl-mono">10.20.4.17</dd><dt>Last seen</dt><dd>3 h ago, 11:02</dd></dl>'))

# ---------------- Feedback ----------------
C.append(('Callout', 'Feedback', 250, """# Callout

A note inside a page that needs reading but does not block it: a neutral `inner` box with an icon chip carrying the tone, a sentence or two, and at most one action.

Prefer the neutral callout. The console's tinted `Alert` (a warning, danger or info wash across the whole box) is kept for the one message that blocks the page: an error that stops a form from saving, a non-production banner. Never stack two.

In the console: `<Alert tone="warning|danger|info">` (console/src/components/ui/alert.tsx); the neutral callout is the round 6 form of it.
""", '\n'.join([
 f'<div class="fl-callout"><span class="fl-chip-icon fl-chip-icon--warning">{I("triangle-alert")}</span><div style="flex:1"><div class="fl-callout__title">4 lights are on battery</div>They switch to every 2 minutes until mains power is back.</div><a href="#" class="fl-btn fl-btn--secondary fl-btn--sm">Show them</a></div>',
 f'<div class="fl-callout"><span class="fl-chip-icon fl-chip-icon--brand">{I("git-pull-request")}</span><div style="flex:1"><div class="fl-callout__title">Settings came from floor.toml</div>Fields you change here can go back to the repository as a pull request.</div></div>',
 f'<div class="fl-alert fl-alert--danger" role="alert">{I("circle-alert")}<div>Couldn\'t save. The name "street-lights" is taken in this team.</div></div>',
])))

C.append(('Toast', 'Feedback', 230, """# Toast

A short confirmation or failure in the bottom-right corner (bottom, full width, on phones), on `popover` with `float-shadow`; it leaves on its own after a few seconds unless it failed.

Title in medium `heading`, one line of detail in 14px `subtle`, an icon chip (success check, danger alert, or a spinner while it runs) and a close button. Say what happened with the thing's name: "Deployed api", "Couldn't reach SL-GW-0141". Never a toast for something the page already shows.

In the console: `toast()` (console/src/components/ui/toast.tsx).
""", '\n'.join([
 f'<div class="fl-toast" role="status"><span class="fl-toast__icon">{I("check", 14, 2.5)}</span><div class="fl-toast__text"><div class="fl-toast__title">Deployed api</div><div class="fl-toast__desc">4e1c9a2 is live on api.street-lights.floor.app.</div></div><button type="button" class="fl-toast__close" aria-label="Dismiss">{I("x")}</button></div>',
 f'<div class="fl-toast" role="alert"><span class="fl-toast__icon fl-toast__icon--danger">{I("circle-alert", 14, 2.25)}</span><div class="fl-toast__text"><div class="fl-toast__title">Couldn\'t reach SL-GW-0141</div><div class="fl-toast__desc">It was last seen 3 h ago. Check its power, then try again.</div></div><button type="button" class="fl-toast__close" aria-label="Dismiss">{I("x")}</button></div>',
])))

C.append(('Skeleton', 'Feedback', 170, """# Skeleton

Grey bars in the shape of what is loading, pulsing gently, so the page keeps its layout while data arrives.

Draw the real layout (rows, title, tiles) with `fl-skeleton` bars at the text's height (`--text` 10px, `--title` 18px) and real widths; keep headers, tabs and buttons real. Pulse stops under reduced motion. Use a skeleton for pages and panes, a spinner only inside a button or toast.

Intentional addition: Ali asked for skeleton loading on every page (round 6).
""", '<div class="fl-card"><div class="fl-card__header"><span class="fl-skeleton fl-skeleton--title" style="width:140px"></span><span class="fl-skeleton" style="width:64px;height:24px;border-radius:999px"></span></div><div class="fl-card__body" style="display:flex;flex-direction:column;gap:14px">' + ''.join(f'<div style="display:flex;gap:12px;align-items:center"><span class="fl-skeleton fl-skeleton--circle" style="width:8px;height:8px"></span><span class="fl-skeleton fl-skeleton--text" style="width:{w}%"></span><span class="fl-skeleton fl-skeleton--text" style="width:12%;margin-left:auto"></span></div>' for w in (38, 52, 30)) + '</div></div>'))

C.append(('EmptyState', 'Feedback', 250, """# EmptyState

What to show when a list has nothing yet: say what is missing, why it matters in a line, and give the one next action, plus the CLI way when there is one.

`fl-empty` centres an icon chip (40px), a 15px medium title, 14px `muted-foreground` text up to 420px wide and the actions (primary first). No illustrations, no jokes. A filtered list that comes back empty says which filter hides the rows and offers to clear it.

Built from the console's DetailState pattern; Ali asked for empty states on every page (round 6).
""", f'<div class="fl-card"><div class="fl-empty"><span class="fl-chip-icon fl-chip-icon--lg">{I("cpu", 20)}</span><div class="fl-empty__title">No devices yet</div><div class="fl-empty__text">Claim a device with the code on its label, or run the agent on a Raspberry Pi and it shows up here.</div><div class="fl-empty__actions"><button type="button" class="fl-btn fl-btn--primary">{I("plus")}Claim a device</button><button type="button" class="fl-btn fl-btn--secondary">{I("terminal")}Use the CLI</button></div></div></div>'))

# ---------------- Overlays ----------------
C.append(('Menu', 'Overlays', 300, """# Menu

A list of actions that opens from a button (⋯, the account row, the team button): `popover`, `radius-lg`, 4px padding, `float-shadow`.

Items are 13.5px `heading` with a 16px `muted-foreground` icon and an optional shortcut at the end; group with `fl-menu__label` and `fl-menu__sep`. The destructive item goes last, in `destructive`, after a separator. Fewer than three actions belong on the page as buttons.

In the console: `DropdownMenu`, `DropdownMenuItem variant="danger"` (console/src/components/ui/dropdown-menu.tsx).
""", f'''<div class="fl-menu" role="menu" style="width:240px">
<div class="fl-menu__label">SL-GW-0141</div>
<button type="button" class="fl-menu__item is-highlighted" role="menuitem">{I("terminal")}Connect<span class="fl-menu__end"><kbd class="fl-kbd">C</kbd></span></button>
<button type="button" class="fl-menu__item" role="menuitem">{I("refresh-cw")}Restart</button>
<button type="button" class="fl-menu__item" role="menuitem">{I("copy")}Copy device ID</button>
<button type="button" class="fl-menu__item" role="menuitem">{I("tag")}Edit tags</button>
<div class="fl-menu__sep" role="separator"></div>
<button type="button" class="fl-menu__item fl-menu__item--danger" role="menuitem">{I("trash-2")}Remove from fleet</button>
</div>'''))

C.append(('Popover', 'Overlays', 230, """# Popover

A small floating panel anchored to its trigger for a quick read or a short form (copy a CLI command, pick a range): 288px wide, `radius-xl`, 16px padding.

It closes on Escape and outside click. Anything longer than a few fields is a sheet or a page.

In the console: `Popover`, `PopoverContent` (console/src/components/ui/popover.tsx).
""", f'''<div class="fl-popover" role="dialog" aria-label="Connect from the CLI" style="display:flex;flex-direction:column;gap:12px">
<div class="type-heading" style="color:var(--heading)">Connect from your terminal</div>
<p style="color:var(--muted-foreground);font-size:13px;line-height:20px">Opens the same session in your own shell. Needs floor 0.18 or newer.</p>
<pre class="fl-code" style="font-size:12px">floor connect sl-gw-0141<button type="button" class="fl-code__copy" aria-label="Copy command">{I("copy")}</button></pre>
</div>'''))

C.append(('Dialog', 'Overlays', 330, """# Dialog

A modal for one decision: confirm a danger, name a new thing. `popover` fill, `radius-2xl` (14px), 24px padding, 512px wide at most, over a 55% black backdrop.

Title in 18px semibold `heading`, a description in `subtle` that names the consequence, the input if any, then the buttons right-aligned: Cancel (ghost or secondary) then the action. A danger dialog asks people to type the name and uses `fl-btn--danger`. Escape and the close button cancel.

In the console: `Dialog`, `DialogContent`, `DialogHeader`, `DialogFooter` (console/src/components/ui/dialog.tsx).
""", f'''<div style="position:relative;display:flex;align-items:center;justify-content:center;padding:24px;border-radius:12px;overflow:hidden;background:var(--background)">
<div class="fl-backdrop"></div>
<div class="fl-dialog" role="dialog" aria-labelledby="pv-dt" aria-describedby="pv-dd"><div class="fl-dialog__body">
<div class="fl-dialog__head"><h2 class="fl-dialog__title" id="pv-dt">Delete Street Lights?</h2><p class="fl-dialog__desc" id="pv-dd">Its 312 devices stop reporting, and its database, files and deploys are deleted. This can't be undone.</p></div>
<div class="fl-field"><label class="fl-label" for="pv-dn">Type <span class="fl-mono">street-lights</span> to confirm</label><input class="fl-input fl-input--mono" id="pv-dn" value="street-li"></div>
<div class="fl-dialog__foot"><button type="button" class="fl-btn fl-btn--ghost">Cancel</button><button type="button" class="fl-btn fl-btn--danger" disabled>Delete project</button></div>
</div><button type="button" class="fl-dialog__close" aria-label="Close">{I("x", 20)}</button></div></div>'''))

C.append(('Sheet', 'Overlays', 360, """# Sheet

A panel that slides over the page from the right (480px) to show one record without leaving the list: a deploy's log, an alert's history. On phones it rises from the bottom with a grab handle.

Header with the record's title and status, then its content, then actions at the bottom. The list behind stays in place; Escape closes it. Use a page, not a sheet, for anything people link to.

In the console: `SheetContent side="right|bottom"` (console/src/components/ui/dialog.tsx).
""", f'''<div style="display:flex;justify-content:flex-end;height:320px;border-radius:12px;overflow:hidden;background:var(--card);border:1px solid var(--border)">
<div class="fl-sheet" role="dialog" aria-label="Deploy 4e1c9a2" style="max-width:380px"><div class="fl-sheet__body">
<div style="display:flex;align-items:center;gap:10px"><span class="type-title-3" style="color:var(--heading);flex:1">Deploy 4e1c9a2</span><span class="fl-badge fl-badge--success">Live</span></div>
<dl class="fl-kv"><dt>App</dt><dd>api</dd><dt>Branch</dt><dd class="fl-mono">main</dd><dt>Took</dt><dd class="fl-num">48 s</dd></dl>
<pre class="fl-code" style="flex:1;margin:0;padding-right:14px"><span class="fl-c-dim">14:02:11</span> Building image
<span class="fl-c-dim">14:02:49</span> Health check passed
<span class="fl-c-dim">14:02:59</span> <span class="fl-c-green">Live</span></pre>
</div></div></div>'''))

# ---------------- Layout ----------------
C.append(('SettingsRow', 'Layout', 260, """# SettingsRow

A setting as a row inside a card: what it is and what it does on the left, the control on the right; rows are divided by `divider` hairlines.

Group related rows in one `fl-card` with a header; put Save in the card's footer strip with a line on what saving does, so each card saves on its own. Switches act at once and need no Save. Danger settings sit last on the page in their own card, with a `fl-btn--danger-outline`.

Intentional addition (round 6, Vercel-style settings).
""", f'''<section class="fl-card"><div class="fl-card__header"><h2 class="fl-card__title">General</h2></div>
<div class="fl-setting"><div class="fl-setting__text"><span class="fl-setting__label">Project name</span><span class="fl-setting__desc">Shown in the sidebar, on invites and in emails.</span></div><div class="fl-setting__control"><input class="fl-input" value="Street Lights" aria-label="Project name"></div></div>
<div class="fl-setting"><div class="fl-setting__text"><span class="fl-setting__label">Time zone</span><span class="fl-setting__desc">For schedules, charts and the audit log.</span></div><div class="fl-setting__control"><button type="button" class="fl-select" aria-label="Time zone"><span class="fl-select__value">Asia/Karachi (UTC+5)</span>{I("chevron-down")}</button></div></div>
<div class="fl-card__footer"><span>Changes apply to every environment.</span><button type="button" class="fl-btn fl-btn--primary fl-btn--sm">Save</button></div></section>'''))

C.append(('AppShell', 'Layout', 420, """# AppShell

The frame of every signed-in page: the sidebar on the ground, then the page's pane, 8px apart and 8px from the window, with the Ask Floor column (360px) on the right at 1280px and wider.

The pane is `card` with a 1px `border`, `radius-xl` and the faint `pane-highlight`; its header is the PaneHeader; the page inside scrolls, up to `page-max` (1320px) wide with 28px top, 32px side and 56px bottom padding. On the devices pages at 1280px and wider a 400px list pane sits between the sidebar and the detail pane. Below 1024px the sidebar is a drawer behind the phone bar (`fl-mobilebar`) and the page sits in one pane, 8px in.

Fill the pane: use a right rail for status and actions instead of a narrow centred column.

In the console: `AppShell` (console/src/components/layout/AppShell.tsx).
""", f'''<div style="display:flex;gap:8px;padding:8px;height:380px;border-radius:12px;background:var(--background)">
<div style="width:150px;display:flex;flex-direction:column;gap:6px;padding:8px 4px"><div style="display:flex;gap:6px;align-items:center">{mark(16)}<span class="fl-skeleton fl-skeleton--text" style="width:60px"></span></div><span class="fl-skeleton" style="height:26px;border-radius:9px;margin:6px 0"></span>{''.join(f'<span class="fl-skeleton fl-skeleton--text" style="width:{w}%;margin:5px 4px"></span>' for w in (60,70,52,64,58,48))}</div>
<div class="fl-pane" style="flex:1"><div class="fl-panehead" style="height:38px"><span class="fl-skeleton fl-skeleton--text" style="width:160px"></span></div><div style="padding:18px 20px;display:flex;flex-direction:column;gap:12px"><span class="fl-skeleton fl-skeleton--title" style="width:30%"></span><div style="display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:10px">{''.join('<div class="fl-card" style="height:70px"></div>' for _ in range(3))}</div><div style="display:grid;grid-template-columns:2fr 1fr;gap:10px"><div class="fl-card" style="height:150px"></div><div class="fl-card" style="height:150px"></div></div></div></div>
<div class="fl-pane" style="width:150px;padding:12px;gap:8px"><span class="fl-stat__label">{I("sparkle", 14)}Ask Floor</span><span class="fl-skeleton fl-skeleton--text" style="width:80%"></span><span class="fl-skeleton fl-skeleton--text" style="width:60%"></span></div>
</div>''', {'ground': True}))

# ---------------- Brand ----------------
C.append(('Logo', 'Brand', 230, """# Logo

Parquet: four boards in a basket weave around one lit tile, with the lowercase "floor" wordmark. Use the files in Assets › Logos, exactly as drawn.

On dark grounds the boards are snow `logo-snow` (#F2F4F7) and the lit tile Signal green `logo-signal-green` (#4CC38A); on light grounds ink `logo-ink` (#14171C) and Floor green `logo-floor-green` (#2B6A3F). On a project's colour band the whole mark is white. Below 25px use the small master, with wider seams: the favicon and the 18px sidebar mark. The app icon sets the dark mark on an ink rounded square (corner 24% of its side).

Never recolour the lit tile to another hue except a project's own colour, never outline, stretch or add effects, and never rebuild the wordmark in live type.

In the console: `<FloorLogo height tone>` and `<FloorMark size tone tile light>` (console/src/components/brand/FloorLogo.tsx, logo-paths.ts).

In the product chrome (sidebar, mobile bar) the mark follows the theme: boards in `--logo-boards`, lit tile in `--logo-lit`.
""", f'''<div style="display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:12px">
<div style="display:flex;align-items:center;justify-content:center;height:120px;border-radius:12px;background:#08090a">{lockup(36, 'dark')}</div>
<div style="display:flex;align-items:center;justify-content:center;height:120px;border-radius:12px;background:#ffffff;border:1px solid var(--border)">{lockup(36, 'ink')}</div>
<div style="display:flex;align-items:center;justify-content:center;gap:20px;height:120px;border-radius:12px;background:#08090a">{mark(48, 'dark' )}<span style="display:inline-flex;align-items:center;justify-content:center;width:56px;height:56px;border-radius:13.4px;background:#14171C">{mark(35, 'dark')}</span>{mark(18, 'dark')}</div>
</div>'''))
