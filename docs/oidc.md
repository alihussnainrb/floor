# Signing in to products with Floor (OIDC)

Floor is a standard OpenID Connect provider. A product (Smart Access Control, Smart Traffic,
street-lights, …) stops storing passwords: it sends users to Floor, gets back signed tokens,
and checks the user's role in its own project.

- Issuer: floord's `server.public_url`, e.g. `https://app.usefloor.dev` (dev:
  `http://127.0.0.1:8080`).
- Discovery: `{issuer}/.well-known/openid-configuration`
- Keys: `{issuer}/.well-known/jwks.json` (ES256)

## 1. Register the product

In the console: **your project → Settings → Sign-in and access → Add client** (a `service` client
is a server key, under **Auth → Keys and URLs**), or with the CLI:

```bash
floor roles set sl "admin=Manages gateways and schedules" "viewer=Read-only dashboard"
floor clients create sl sl-dashboard --name "Street Lights dashboard" --kind web \
  --redirect https://street-lights.example.com/auth/callback \
  --logout-redirect https://street-lights.example.com/
floor clients create sl sl-backend --name "Street Lights API" --kind service   # prints a secret once
```

| Kind | Used by | Flow |
|---|---|---|
| `web` | Browser dashboards | Authorization code + PKCE (no secret) |
| `native` | Expo / mobile apps | Authorization code + PKCE; custom-scheme redirects (`myapp://…`) allowed |
| `service` | Product backends calling other services | Client credentials with the secret |

Users need a role in the project (Identity → user → Project roles) to sign in to it. Users
with no role there are refused on the sign-in page.

## 2. Sign users in (web or native)

1. Create a PKCE pair: a random `code_verifier` (43–128 chars) and
   `code_challenge = BASE64URL(SHA256(code_verifier))`. Also a random `state` and `nonce`.
2. Send the browser to:

   ```
   {issuer}/oauth/authorize?client_id=sl-dashboard
     &redirect_uri=https://street-lights.example.com/auth/callback
     &response_type=code&scope=openid%20profile%20email
     &state=…&nonce=…&code_challenge=…&code_challenge_method=S256
   ```

   Floor shows its hosted page ("Sign in to Street Lights"), or redirects straight back if the
   user is already signed in to Floor in this browser. Add `prompt=login` to force the
   password, or `prompt=none` to fail with `login_required` instead of showing the page.
3. Floor redirects to `redirect_uri?code=…&state=…`. Check `state`, then exchange the code
   (within 60 seconds; codes work once):

   ```bash
   curl -X POST {issuer}/oauth/token \
     -d grant_type=authorization_code -d code=… -d client_id=sl-dashboard \
     -d redirect_uri=https://street-lights.example.com/auth/callback -d code_verifier=…
   ```

   Response: `access_token` and `id_token` (both ES256 JWTs, 15 minutes), `refresh_token`
   (opaque, 30 days), `expires_in`, `scope`.
4. Refresh before expiry with `grant_type=refresh_token&refresh_token=…&client_id=…`. Each
   refresh returns a **new** refresh token; store it and drop the old one. Presenting a used
   refresh token revokes the whole chain (the user has to sign in again). For 30 seconds after
   a refresh, the old token still gets the same new one instead: that's two requests refreshing
   at the same moment, or one that lost the answer and asked again.
5. Sign out: clear your own session, revoke the refresh token at `{issuer}/oauth/revoke`
   (`token=…&client_id=…`), then send the browser to
   `{issuer}/oauth/logout?client_id=sl-dashboard&post_logout_redirect_uri=https://street-lights.example.com/`
   to end Floor's SSO session too.

Any certified OIDC client library works (`openid-client`, `oauth4webapi`, `expo-auth-session`);
point it at the discovery URL.

## 3. Check tokens in the product backend

Verify access tokens locally against the JWKS; no call to Floor per request. With
[`jose`](https://github.com/panva/jose) in a Bun/Hono backend:

```ts
import { createRemoteJWKSet, jwtVerify } from 'jose'

const ISSUER = process.env.FLOOR_ISSUER! // e.g. https://app.usefloor.dev
const jwks = createRemoteJWKSet(new URL(`${ISSUER}/.well-known/jwks.json`))

export async function requireUser(authorization: string | undefined) {
  const token = authorization?.replace(/^Bearer /, '')
  if (!token) throw new Error('unauthorized')
  const { payload } = await jwtVerify(token, jwks, {
    issuer: ISSUER,
    audience: 'sl-dashboard',
    algorithms: ['ES256'],
  })
  if (payload.token_use !== 'access' || payload.project !== 'sl') throw new Error('unauthorized')
  return {
    userId: payload.sub!,
    email: payload.email as string,
    org: payload.org as string | null, // e.g. "lahore-lighting"
    role: (payload.roles as string[])[0], // e.g. "viewer"
  }
}
```

Access token claims:

| Claim | Example | Meaning |
|---|---|---|
| `sub` | `01a1a2…` | Floor user ID (stable; use it as the foreign key) |
| `aud`, `client_id` | `sl-dashboard` | The client the token was issued to |
| `project` | `sl` | Project slug |
| `roles` | `["viewer"]` | The user's role in this project (one today) |
| `org` | `lahore-lighting` | The user's organization slug, or null |
| `email`, `name` | | Profile |
| `scope` | `openid profile email` | Granted scopes |
| `token_use` | `access` | `access`, or `service` for client-credentials tokens |

The product still decides what each role may do (e.g. which junctions a warden sees).

## 4. Backend-to-backend (service clients)

```bash
curl -X POST {issuer}/oauth/token -u sl-backend:$SL_BACKEND_SECRET -d grant_type=client_credentials
```

The access token has `sub: "client:sl-backend"`, `token_use: "service"` and the project, and
lasts 15 minutes. Rotate the secret from the console or with `floor clients rotate-secret`; the
old one stops working immediately.

## Security notes

- Redirect URIs match exactly. https only, except `http://localhost` / `127.0.0.1` for
  development; custom schemes only for `native` clients.
- PKCE (S256) is mandatory for every user sign-in.
- The SSO cookie is HttpOnly and SameSite=Lax. When the issuer is https it's Secure and named
  `__Host-floor_sso`, which browsers take only from Floor's own hostname: a page on a hostname
  beside it can't sign someone in as somebody else. On http (development) it's `floor_sso`.
- Disabling a user or "Sign out all" ends their console and SSO sessions and revokes every
  refresh token; access tokens already issued expire within 15 minutes.
- Signing keys are sealed with the floord master key at rest. Changing `server.public_url`
  changes the issuer, so existing tokens stop validating.
