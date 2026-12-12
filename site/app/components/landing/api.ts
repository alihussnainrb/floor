import { FLOOR_ORIGIN } from './data';

// The public site is deployed separately from the Floor API.
export function api(path: string) {
  const { hostname, port } = window.location;
  if (hostname === 'localhost' || hostname === '127.0.0.1') {
    // `next dev` beside a local floord.
    return port === '8080' ? path : `http://127.0.0.1:8080${path}`;
  }
  return hostname === new URL(FLOOR_ORIGIN).hostname ? path : `${FLOOR_ORIGIN}${path}`;
}
