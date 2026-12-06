// Made from the approved landing design (claude.ai artifact H6MFY79v6tR6jrXXy7UyCK).
import { Icon } from './icons';

/** The FAQ's plus, a minus once the answer is open. */
function Sign() {
  return (
    <>
      <span className="f-plus"><Icon name="plus" size={18} stroke={2} /></span>
      <span className="f-minus"><Icon name="minus" size={18} stroke={2} /></span>
    </>
  );
}

/** The opening: what Floor is, the two ways to start, and the AI tools that can drive it. */
export function Hero() {
  return (
<section className="f-hero" id="top">
<div className="f-glow" aria-hidden="true"></div>
<div className="f-wrap">
<a className="f-badge" href="#changelog"><b>New</b>Device types, telemetry and rules<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="m9 6 6 6-6 6" /></svg></a>
<h1 className="f-h1"><span>The floor your connected</span><span className="f-dim">products stand on.</span></h1>
<p className="f-lead">Devices, telemetry, rules, firmware, users, a database and messages for every product you make. Hosted by us, or on your own server.</p>
<div className="f-cta">
<a className="f-btn f-btn-pri" href="#start">Request early access<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M5 12h14M13 6l6 6-6 6" /></svg></a>
<a className="f-btn f-btn-out" href="/docs">Read the docs</a>
</div>
<p className="f-fine"><span><svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="#4CC38A" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="m5 12 5 5 9-10" /></svg>Hosted, or on your own server</span><span><svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="#4CC38A" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="m5 12 5 5 9-10" /></svg>One Rust server and Postgres</span><span><svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="#4CC38A" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="m5 12 5 5 9-10" /></svg>Docs your AI tools can read</span></p>
</div>
<div className="f-with">
<div className="f-with-label">Your AI tools can run it,<br />through MCP and the CLI</div>
<div className="f-with-names"><span>Claude Code</span><span>Cursor</span><span>Codex</span><span>Windsurf</span><span>VS Code</span><span>Zed</span></div>
</div>
</section>
  );
}

const check = (
  <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="#4CC38A" strokeWidth="2.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="m5 12 5 5 9-10" /></svg>
);

/** A tile's title with its state on the right. */
function TileHead({ title, tag }: { title: string; tag?: string }) {
  return (
    <div className="f-tile-head">
      <h3>{title}</h3>
      {tag ? <span className="f-tag f-tag-on">{tag}</span> : null}
    </div>
  );
}

/** How devices talk to Floor, then the four steps from a box on a pole to a trusted device. */
export function DevicesAndHow() {
  return (
<>
<section className="f-sec" id="devices">
<div className="f-wrap">
<div className="f-head">
<div><p className="f-eye"><i></i>Bring any device</p><h2 className="f-h2">Your hardware, as it is. <span>Floor meets it where it talks.</span></h2></div>
<p className="f-sub">A device makes its own key, claims itself and reports. Anything that speaks MQTT can join today.</p>
</div>
<div className="f-grid f-bento f-bento-dev">
  <div className="f-box f-b-mqtt">
    <TileHead title="MQTT" tag="Ready" />
    <p>A topic tree per device, and a token it renews itself every hour.</p>
    <div className="f-vis">
      <div className="f-feed f-mono">
        <div className="f-feed-top"><span className="c">publish</span> street-lights/GLB-0577/telemetry<span className="f-live">live</span></div>
        <div><span className="c">18:34:02</span><span className="s">{'{"power_w": 86, "lamp_on": true}'}</span></div>
        <div><span className="c">18:34:32</span><span className="s">{'{"power_w": 85, "lamp_on": true}'}</span></div>
        <div><span className="c">18:35:02</span><span className="s">{'{"power_w": 87, "lamp_on": true}'}</span></div>
      </div>
      <div className="f-kv f-kv-pad"><span>Token</span><b>renews itself · every hour</b></div>
    </div>
  </div>
  <div className="f-box f-b-claim">
    <TileHead title="Claim codes" tag="Ready" />
    <p>A code printed on the box lets a device in at once. Without one, it waits for you.</p>
    <div className="f-vis">
      <div className="f-label">
        <div className="f-label-top"><span>Street light controller v3</span><span className="f-mono">GLB-0577</span></div>
        <span className="f-label-k">Claim code</span>
        <b className="f-mono">K4M7-0119-77Q2</b>
      </div>
      <ul className="f-steps-done">
        <li>{check}Claimed with its code</li>
        <li>{check}Active, no one asked</li>
        <li>{check}Token for 1 h</li>
      </ul>
    </div>
  </div>
  <div className="f-box f-b-http">
    <TileHead title="HTTP" tag="Ready" />
    <p>Claim and get a token over plain HTTPS, for devices that wake, send and sleep.</p>
    <div className="f-vis"><div className="f-code f-mono"><span className="k">{"POST"}</span>{" /v1/devices/claim\n"}<span className="c">{"→ 201 · active · SHA-256 4F:1C:…"}</span></div></div>
  </div>
  <div className="f-box f-b-sdk">
    <TileHead title="Device SDKs" tag="Ready" />
    <p>Keys, claims, token renewal, commands, settings and updates, done for your firmware.</p>
    <div className="f-vis">
      <ul className="f-steps-done f-sdks">
        <li>{check}<b>C</b><span>ESP-IDF, Zephyr, bare metal</span></li>
        <li>{check}<b>Rust</b><span>Linux devices and gateways</span></li>
      </ul>
    </div>
  </div>
  <div className="f-box f-b-next">
    <TileHead title="Coming next" />
    <ul className="f-next">
      <li>X.509 certificates and QR</li>
      <li>CoAP and LwM2M</li>
      <li>LoRaWAN</li>
    </ul>
  </div>
</div>
</div>
</section>
<section className="f-sec" id="how">
<div className="f-wrap">
<div className="f-head">
<div><p className="f-eye"><i></i>How it works</p><h2 className="f-h2">From a box on a pole <span>to a device you trust.</span></h2></div>
<p className="f-sub">Four steps, each a small file or a click. The same files live in your repo and in the console.</p>
</div>
<div className="f-grid f-bento f-bento-how">
  <div className="f-box f-b-1">
    <span className="f-step f-mono">01</span><h3>Describe it</h3>
    <p>A type says what the device reports, what you can set and the commands it takes.</p>
    <div className="f-vis"><div className="f-code f-mono"><span className="c">{"# types/controller-v3.toml"}</span>{"\n"}<span className="k">{"[telemetry.power_w]"}</span>{"\nunit      = "}<span className="s">{"\"W\""}</span>{"\nexpect_on = [80, 95]\n\n"}<span className="k">{"[telemetry.lamp_on]"}</span>{"\ntype      = "}<span className="s">{"\"bool\""}</span></div></div>
  </div>
  <div className="f-box f-b-2">
    <span className="f-step f-mono">02</span><h3>Let it in</h3>
    <p>It claims itself with its key. With a code it joins at once; without one it waits for you.</p>
    <div className="f-vis"><div className="f-mini f-queue">
      <div className="f-queue-row"><span className="f-mono">GLB-0577</span><span>claim code</span><span className="f-tag f-tag-on">Active</span></div>
      <div className="f-queue-row"><span className="f-mono">GLB-0612</span><span>no code</span><span className="f-tag f-tag-warn">Pending</span></div>
      <div className="f-queue-act"><span className="f-ui-btn" style={{ background: "#F2F4F7", color: "#0B0D10" }}>Approve GLB-0612</span><span className="f-ui-btn" style={{ boxShadow: "inset 0 0 0 1px #2C323C", color: "#C9CED6" }}>Reject</span></div>
    </div></div>
  </div>
  <div className="f-box f-b-3">
    <span className="f-step f-mono">03</span><h3>Watch it</h3>
    <p>Every reading is checked against its type, kept and rolled up. Ask any field, by any place.</p>
    <div className="f-vis"><div className="f-mini">
      <div className="f-kv" style={{ borderTop: 0, marginBottom: "6px" }}><span>power_w · Gulberg · today</span><b>86 W <span style={{ color: "#737B87", fontWeight: 400 }}>usual 85</span></b></div>
      <svg viewBox="0 0 440 110" preserveAspectRatio="none" style={{ width: "100%", height: "110px", display: "block" }} aria-hidden="true">
        <defs><linearGradient id="f-watch" x1="0" x2="0" y1="0" y2="1"><stop offset="0" stopColor="#4CC38A" stopOpacity=".22" /><stop offset="1" stopColor="#4CC38A" stopOpacity="0" /></linearGradient></defs>
        <path d="M0,98 L60,95 L110,34 L180,24 L260,22 L320,27 L360,82 L440,98 L440,110 L0,110 Z" fill="url(#f-watch)" />
        <polyline fill="none" stroke="#3B434E" strokeWidth="1.5" strokeDasharray="4 4" points="0,98 60,96 110,38 180,28 260,26 320,31 360,85 440,98" />
        <polyline fill="none" stroke="#4CC38A" strokeWidth="2" points="0,98 60,95 110,34 180,24 260,22 320,27 360,82 440,98" />
      </svg>
      <div className="f-days"><span>00:00</span><span>06:00</span><span>12:00</span><span>18:00</span><span>now</span></div>
    </div></div>
  </div>
  <div className="f-box f-b-4">
    <span className="f-step f-mono">04</span><h3>Act on it</h3>
    <p>Rules act per device as readings arrive. Replay one on last week before it goes live.</p>
    <div className="f-vis"><div className="f-code f-mono">{"when = "}<span className="s">{"\"power_w < 60\""}</span>{"\nfor  = "}<span className="s">{"\"10m\""}</span>{"\n\n"}<span className="c">{"replayed 7 days: fired once"}</span></div></div>
  </div>
</div>
</div>
</section>
</>
  );
}

/** Rules replayed on last week, firmware in waves that stop themselves. */
export function Safe() {
  return (
<section className="f-sec" id="safe">
<div className="f-wrap">
<div className="f-head">
<div><p className="f-eye"><i></i>Safe to change</p><h2 className="f-h2">A live fleet, <span>changed without a held breath.</span></h2></div>
<p className="f-sub">Try a rule on last week before it goes live. Send firmware in waves that stop themselves when a wave goes wrong.</p>
</div>
<div className="f-grid" style={{ gridTemplateColumns: "repeat(2, minmax(0, 1fr))" }}>
<div className="f-box" style={{ padding: "28px" }}><h3>Replay a rule on last week</h3><p>See exactly when it would have fired, for which devices, before anyone gets a message.</p>
<div className="f-vis"><div className="f-mini" style={{ padding: "18px" }}>
<div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", marginBottom: "16px" }}><span className="f-mono" style={{ color: "#E6E9ED", fontSize: "13px" }}>lamp-under-power</span><span className="f-tag">Replay · 7 days</span></div>
<div className="f-bars" aria-hidden="true"><i style={{ height: "23%" }}></i><i style={{ height: "27%" }}></i><i style={{ height: "41%" }}></i><i style={{ height: "42%" }}></i><i style={{ height: "44%" }}></i><i style={{ height: "44%" }}></i><i style={{ height: "27%" }}></i><i style={{ height: "24%" }}></i><i style={{ height: "18%" }}></i><i style={{ height: "33%" }}></i><i style={{ height: "38%" }}></i><i style={{ height: "42%" }}></i><i style={{ height: "44%" }}></i><i style={{ height: "100%", background: "#F04438" }}></i><i style={{ height: "32%" }}></i><i style={{ height: "20%" }}></i><i style={{ height: "21%" }}></i><i style={{ height: "26%" }}></i><i style={{ height: "43%" }}></i><i style={{ height: "48%" }}></i><i style={{ height: "43%" }}></i><i style={{ height: "37%" }}></i><i style={{ height: "29%" }}></i><i style={{ height: "19%" }}></i><i style={{ height: "24%" }}></i><i style={{ height: "25%" }}></i><i style={{ height: "38%" }}></i><i style={{ height: "42%" }}></i><i style={{ height: "51%" }}></i><i style={{ height: "38%" }}></i><i style={{ height: "30%" }}></i><i style={{ height: "25%" }}></i><i style={{ height: "20%" }}></i><i style={{ height: "33%" }}></i><i style={{ height: "36%" }}></i><i style={{ height: "46%" }}></i><i style={{ height: "51%" }}></i><i style={{ height: "38%" }}></i><i style={{ height: "27%" }}></i><i style={{ height: "22%" }}></i><i style={{ height: "23%" }}></i><i style={{ height: "26%" }}></i><i style={{ height: "43%" }}></i><i style={{ height: "43%" }}></i><i style={{ height: "43%" }}></i><i style={{ height: "39%" }}></i><i style={{ height: "33%" }}></i><i style={{ height: "27%" }}></i><i style={{ height: "24%" }}></i><i style={{ height: "30%" }}></i><i style={{ height: "42%" }}></i><i style={{ height: "49%" }}></i><i style={{ height: "48%" }}></i><i style={{ height: "40%" }}></i><i style={{ height: "29%" }}></i><i style={{ height: "21%" }}></i></div>
<div className="f-days"><span>Mon</span><span>Tue</span><span>Wed</span><span>Thu</span><span>Fri</span><span>Sat</span><span>Sun</span></div>
<div className="f-kv" style={{ marginTop: "14px" }}><span>Would have fired</span><b>once · DHA-2210 · Tue 18:34</b></div>
<div style={{ display: "flex", gap: "8px", marginTop: "12px" }}><span className="f-ui-btn" style={{ flex: "1", background: "#F2F4F7", color: "#0B0D10" }}>Turn it on</span><span className="f-ui-btn" style={{ flex: "1", boxShadow: "inset 0 0 0 1px #2C323C", color: "#C9CED6" }}>Edit the rule</span></div>
</div></div></div>
<div className="f-box" style={{ padding: "28px" }}><h3>Firmware in waves</h3><p>A few devices first, then more. When failures pass your line, the release stops and waits for you.</p>
<div className="f-vis"><div className="f-mini" style={{ padding: "8px 18px 18px" }}>
<div className="f-wave"><b>Wave 1</b><span className="f-track"><i style={{ width: "100%", background: "#4CC38A" }}></i></span><span style={{ textAlign: "right" }}>12 of 12 · done</span></div>
<div className="f-wave"><b>Wave 2</b><span className="f-track"><i style={{ width: "100%", background: "#4CC38A" }}></i></span><span style={{ textAlign: "right" }}>124 of 124 · done</span></div>
<div className="f-wave"><b>Wave 3</b><span className="f-track"><i style={{ width: "38%", background: "#E9B44C" }}></i></span><span style={{ textAlign: "right" }}><span className="f-tag f-tag-warn">Stopped</span></span></div>
<div className="f-wave"><b>Everyone</b><span className="f-track"></span><span style={{ textAlign: "right", color: "#5E6672" }}>waiting</span></div>
<div className="f-kv" style={{ marginTop: "6px" }}><span>Why it stopped</span><b>3.1% failed, over your 2% line</b></div>
<div style={{ display: "flex", gap: "8px", marginTop: "12px" }}><span className="f-ui-btn" style={{ flex: "1", background: "#F2F4F7", color: "#0B0D10" }}>Roll wave 3 back</span><span className="f-ui-btn" style={{ flex: "1", boxShadow: "inset 0 0 0 1px #2C323C", color: "#C9CED6" }}>Resume</span></div>
</div></div></div>
</div>
</div>
</section>
  );
}

/** Hosted or on your own server. */
export function Run() {
  return (
<section className="f-sec" id="run">
<div className="f-wrap">
<div className="f-head">
<div><p className="f-eye"><i></i>Run it</p><h2 className="f-h2">Ours or yours. <span>The same Floor.</span></h2></div>
<p className="f-sub">Start on the hosted Floor in a minute, or run floord on your own Linux server. It does the broker, telemetry, rules, metrics, logs and alerts itself, with Postgres beside it.</p>
</div>
<div className="f-grid" style={{ gridTemplateColumns: "minmax(0, 7fr) minmax(0, 5fr)" }}>
<div className="f-term f-mono" aria-label="Starting from a terminal"><span className="c">{"# the floor CLI"}</span>{"\n"}<span className="p">{"$"}</span>{" curl -fsSL https://usefloor.dev/install.sh | sh\n"}<span className="p">{"$"}</span>{" floor login\n"}<span className="p">{"$"}</span>{" floor projects create street-lights --name \"Street lights\"\n"}<span className="c">{"✓ Street lights is ready"}</span></div>
<div className="f-box"><h3>Inside one floord</h3><p>No Docker on the server, no metrics stack, no log agent. Upgrades are one binary, and migrations run when it starts.</p>
<a className="f-more" href="/docs/ship/self-host">Read the self-hosting guide<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M5 12h14M13 6l6 6-6 6" /></svg></a>
<div className="f-vis f-chips"><span className="f-chip">MQTT broker</span><span className="f-chip">Telemetry store</span><span className="f-chip">Rules</span><span className="f-chip">Metrics</span><span className="f-chip">Logs</span><span className="f-chip">Alerts</span><span className="f-chip">Jobs</span><span className="f-chip">Gateway and TLS</span><span className="f-chip">Docs and MCP</span></div></div>
</div>
</div>
</section>
  );
}

/** Questions asked before. */
export function Faq() {
  return (
<section className="f-sec" id="questions">
<div className="f-wrap">
<p className="f-eye"><i></i>Questions</p>
<h2 className="f-h2">Asked before.</h2>
<div className="f-faq">
<details open><summary>Do my devices need an SDK?<Sign /></summary><p>No. A device needs a P-256 key and MQTT or HTTPS. It claims its hardware ID with its key, gets an hour-long token and publishes under its own topics. The SDKs for C and Rust take care of the key, the claim, the hourly token and the topics.</p></details>
<details><summary>How does a device prove it's ours?<Sign /></summary><p>With its own key and a claim code printed on its box. A device without a code waits until someone in the project approves it. Certificates from your factory's CA come next.</p></details>
<details><summary>Where is telemetry kept, and for how long?<Sign /></summary><p>In Postgres, by day. Raw readings stay 30 days unless you change it; 5-minute rollups a year; hourly ones as long as you like.</p></details>
<details><summary>Can my AI tools use Floor?<Sign /></summary><p>Yes. The docs come as Markdown and llms.txt, and Floor has an MCP server, so an agent can read your project and, with a token you give it, change it.</p></details>
<details><summary>What does it run on?<Sign /></summary><p>A Linux server with systemd and Postgres. floord is one Rust binary; cameras and files add one small service each.</p></details>
</div>
</div>
</section>
  );
}

