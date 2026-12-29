// Runs only for the paths in wrangler.jsonc's run_worker_first; Cloudflare serves the console's
// files itself. On a route, fetch goes to the server that the hostname's DNS record names, with the
// same hostname, WebSockets included.
export default {
  fetch: (request) => fetch(request),
}
