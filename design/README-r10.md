# Round 10 and the Floor design system: how to regenerate

- Design system artifact "Floor": https://claude.ai/artifact/JRMpCKq5gy9KiTfNsA9hvE
- Its generator: ds/gen/gen_ds.py (tokens.py = colour/type/space tokens, comps.py = 34 component cards,
  fl.py = logo mark/lockup + icon helper). Icons: ds/tools/icons.json (lucide paths, made by icons.mjs;
  icons.mjs overwrites the file with only the names you pass, so always pass the full list).
  The scripts expect to live at /home/user/ds/gen and /home/user/ds/tools; copy them back there first.
- Canvas boards: gen_r10.py (expects /home/user/ds/gen/fl.py and writes into /home/user/canvas/project).
  Shared page layout: r10/r10.css (goes to project/r10/r10.css in the canvas).
  The canvas also needs project/ds/floor/{tokens.css,tokens.json,components/bundle.css,fonts/*} copied
  from the design system artifact (copy_file).
