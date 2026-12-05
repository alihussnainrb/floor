import { CHANGES, GROUPS, LEARN, SIGN_IN, START } from './data';
import { Icon, Mark } from './icons';

/** Everything a project gets, in a grid of sixteen. */
export function Products() {
  return (
    <section className="f-sec" id="build">
      <div className="f-wrap">
        <div className="f-head">
          <div>
            <p className="f-eye">
              <i />
              What&apos;s in it
            </p>
            <h2 className="f-h2">
              Everything a connected product needs. <span>Nothing to glue.</span>
            </h2>
          </div>
          <p className="f-sub">
            Each project gets all sixteen, with its own data, users and colour. Turn on what you use; the rest
            stays out of the way.
          </p>
        </div>
        <div className="f-pgrid">
          {GROUPS.flatMap((g) =>
            g.products.map((p) => (
              <a key={p.name} href={p.href}>
                <span className="f-pico">
                  <Icon name={p.icon} size={20} />
                </span>
                <span className="f-pgroup">{g.name}</span>
                <b>{p.name}</b>
                <small>{p.desc}</small>
                <span className="f-pgo">
                  <Icon name="arrow" size={16} stroke={2} />
                </span>
              </a>
            )),
          )}
        </div>
      </div>
    </section>
  );
}

export function Changelog() {
  return (
    <section className="f-sec" id="changelog">
      <div className="f-wrap">
        <div className="f-head">
          <div>
            <p className="f-eye">
              <i />
              Changelog
            </p>
            <h2 className="f-h2">
              What&apos;s new <span>on the floor.</span>
            </h2>
          </div>
        </div>
        <div className="f-log">
          {CHANGES.map((c) => (
            <div key={c.title}>
              <time className="f-mono">{c.date}</time>
              <span>
                <b>{c.title}</b>
                <p>{c.text}</p>
              </span>
            </div>
          ))}
        </div>
      </div>
    </section>
  );
}

export function Footer() {
  const products = [0, 2, 3, 5].map((i) => GROUPS[0].products[i]).concat(GROUPS[1].products[0], GROUPS[1].products[1], GROUPS[2].products[0]);
  return (
    <footer className="f-foot">
      <div className="f-foot-in">
        <div>
          <a className="f-brand" href="#top">
            <Mark size={22} />
            floor
          </a>
          <p style={{ margin: '14px 0 0', fontSize: 14, color: '#737B87', maxWidth: 300, lineHeight: 1.6 }}>
            The floor your connected products stand on.
          </p>
        </div>
        <nav aria-label="Products">
          <b>Products</b>
          {products.map((p) => (
            <a key={p.name} href={p.href}>
              {p.name}
            </a>
          ))}
        </nav>
        <nav aria-label="Developers">
          <b>Developers</b>
          {LEARN.map((p) => (
            <a key={p.name} href={p.href}>
              {p.name}
            </a>
          ))}
          <a href="/docs/reference/cli">floor CLI</a>
          <a href="/docs/reference/crate">Rust framework</a>
        </nav>
        <nav aria-label="Floor">
          <b>Floor</b>
          <a href="#changelog">Changelog</a>
          <a href="/docs/ship/self-host">Self-host</a>
          <a href={SIGN_IN}>Sign in</a>
          <a href={START}>Request early access</a>
        </nav>
      </div>
      <div className="f-word" aria-hidden="true">
        floor
      </div>
    </footer>
  );
}
