import { CHANGES, GROUPS, LEARN, SIGN_IN, START } from './data';
import { Icon } from './icons';
import { FloorLogo } from '../logo';

export function Products() {
  return (
    <section className="f-sec" id="build">
      <div className="f-wrap">
        <p className="f-eye">Platform</p>
        <h2 className="f-h2">The services behind your product.</h2>
        <p className="f-sub">
          Each project has its own devices, users and data. Choose the services you need.
        </p>
        <div className="f-catalog">
          {GROUPS.map((group) => (
            <div key={group.name}>
              <h3>{group.name}</h3>
              {group.products.map((p) => (
                <a key={p.name} href={p.href}>
                  <Icon name={p.icon} size={19} />
                  {p.name}
                  <Icon name="arrow" size={15} />
                </a>
              ))}
            </div>
          ))}
        </div>
      </div>
    </section>
  );
}

export function Changelog() {
  return (
    <section className="f-sec" id="changelog">
      <div className="f-wrap f-split">
        <div>
          <p className="f-eye">Changelog</p>
          <h2 className="f-h2">What’s new in Floor</h2>
        </div>
        <div className="f-log">
          {CHANGES.map((c) => (
            <article key={c.title}>
              <time className="f-mono">{c.date}</time>
              <h3>{c.title}</h3>
              <p>{c.text}</p>
            </article>
          ))}
        </div>
      </div>
    </section>
  );
}

export function Footer() {
  return (
    <footer className="f-foot">
      <div className="f-wrap f-foot-in">
        <div>
          <a className="f-brand" href="#top">
            <FloorLogo />
          </a>
          <p>The floor your connected products stand on.</p>
        </div>
        <nav aria-label="Products">
          <b>Products</b>
          <a href="#product">Fleet monitoring</a>
          <a href="#devices">Devices</a>
          <a href="#how">Telemetry</a>
          <a href="#safe">Rules and firmware</a>
          <a href="#build">All services</a>
        </nav>
        <nav aria-label="Developers">
          <b>Developers</b>
          {LEARN.map((p) => (
            <a key={p.name} href={p.href}>
              {p.name}
            </a>
          ))}
          <a href="/docs/reference/cli">Floor CLI</a>
          <a href="/docs/reference/crate">Rust framework</a>
        </nav>
        <nav aria-label="Floor">
          <b>Floor</b>
          <a href={SIGN_IN}>Sign in</a>
          <a href={START}>Request early access</a>
          <a href="#changelog">Changelog</a>
          <a href="#questions">FAQ</a>
          <a href="#features">Request a feature</a>
        </nav>
      </div>
      <div className="f-wrap f-legal">
        <span>© 2026 Floor</span>
        <a href="https://github.com/alihussnainrb/floor">
          <Icon name="github" size={17} />
          Open source on GitHub
        </a>
      </div>
    </footer>
  );
}
