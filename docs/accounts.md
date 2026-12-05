# Accounts: staff, customers and early access

Floor's console has two kinds of people:

- **Staff** (`users.operator`): Floor's own team. They see everything: the server, every
  project, every team, and **Accounts** (Early access, People, Teams).
- **Customers** (`users.customer`): people from a team (an organization). They see only their
  team's projects (`core.projects.org_id`), and only the project pages that use the project's
  own API (`/v1/projects/{slug}/…`). Their role in the team is `users.team_role`: `owner` or
  `developer`.

## Early access

New accounts are set in **Accounts › Early access › New accounts** (`identity.signup_settings`):

| Mode | What the landing page's form does |
| --- | --- |
| `early_access` (default) | Saves a request; staff approve or decline it. |
| `closed` | Says Floor isn't taking new teams. Nothing is saved. |
| `open` | Approves the request straight away. |

The form posts to `POST /v1/early-access` (any origin may send it and `GET
/v1/early-access/status`, so the landing page can live elsewhere, such as Vercel). Asking again
with the same email updates a waiting request; an email that has an account already gets the
same answer and changes nothing. A hidden `website` field catches bots, and asking is rate
limited by address and by email.

**Approving** makes the account (a customer, `invited`) and a one-time link to
`/onboard#token=…`, valid for 7 days. Floor emails it from its own email sender; when it has
none, the console shows the link for staff to send themselves. **Send a new link** makes a
fresh one for someone who hasn't used theirs (the old one stops working).

**Onboarding** (`/onboard`): the link signs them in, then they

1. pick how to sign in next time: a passkey here, GitHub (matched by a verified email) or a
   link by email, whichever this Floor offers;
2. name their team (`POST /v1/team`, which makes the organization and makes them its owner);
3. make a first project, or skip.

## Teams

**Accounts › Teams** lists every team: its people, the projects it owns, and where it came from
(who approved it). **Suspend** locks a team's people out of the console (every request answers
403, their own account included) until it's reactivated; its projects keep running. Floor's
own team (`floor`) can't be suspended, and a team can be deleted only when it has no people and
no projects.

## What customers can't do yet

- Use the Floor-wide pages and lists: devices, deploys, releases, messages, alerts, logs,
  media, maps and data services are staff's until they're scoped to a team.
- Invite others to their team.
- Make access tokens or sign in the CLI.
- Use the assistant (it works with staff's tools).
