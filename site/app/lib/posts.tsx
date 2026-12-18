import type { ReactNode } from 'react';

export type Post = {
  slug: string;
  title: string;
  summary: string;
  topic: string;
  cover: string;
  guide: { title: string; href: string };
  body: ReactNode;
};

// Newest first. The landing page, blog, post navigation and sitemap all use this list.
export const posts: Post[] = [
  {
    slug: 'inside-floor-deploy',
    title: 'What happens when you run floor deploy?',
    summary:
      'Follow one release from a local build to the moment the first request reaches your new backend.',
    topic: 'Deployments',
    cover: 'release',
    guide: { title: 'Deploy a backend', href: '/docs/ship/deploy' },
    body: (
      <>
        <p>
          Imagine adding due dates to an issue tracker. You have a migration that adds a column, a Rust
          handler that reads it, and a date picker in the dashboard. They fit in one commit. How do they reach
          production without breaking the version people are using?
        </p>
        <h2>One file leaves your machine</h2>
        <p>
          Run <code>floor deploy</code> from the directory containing <code>floor.toml</code>. Floor runs the
          build commands for the targets you declared, then packages their output into a single{' '}
          <code>.floor</code> file. The API and the dashboard each have their own part in the archive.
        </p>
        <p>
          A manifest records the release, the commit and a checksum for each part. Floor verifies the uploaded
          parts before starting a deployment for each target. That distinction matters. Sharing a release file
          doesn’t mean the API and the dashboard switch at the same instant.
        </p>
        <h2>Two backend versions can share a schema</h2>
        <p>
          Before the new backend serves a request, Floor runs its migrations. The current process is still
          serving traffic. Adding a nullable <code>due_at</code> column works well here. Old handlers can keep
          writing issues without one, and the new handler can read older rows.
        </p>
        <pre>
          <code>ALTER TABLE issues ADD COLUMN due_at timestamptz;</code>
        </pre>
        <p>
          Renaming an existing column is trickier. Add the replacement first, update readers and writers, and
          remove the old column in a later release. A failed health check can leave the previous binary
          serving requests against the updated database.
        </p>
        <h2>What counts as healthy?</h2>
        <p>
          Floor starts the new process alongside the old one and probes the configured health path. A response
          below 500 passes. A typo that returns 404 can therefore pass too. Check the path against your local
          backend and make the handler return a 5xx response while the app cannot serve requests.
        </p>
        <pre>
          <code>{'[backend]\nmount = "issues.example.com/api"\nhealth = "/api/health"'}</code>
        </pre>
        <p>
          If the new process exits or fails the check for 90 seconds, the deployment fails. Once it passes,
          Floor moves the route and triggers to the new version and gives in-flight requests on the old
          process up to 30 seconds to finish.
        </p>
        <p>
          For the date picker, one last test is worth doing. Open yesterday’s dashboard against today’s API.
          If it can still create an issue, you’ve covered the overlap that a green deploy log alone can’t
          test.
        </p>
      </>
    ),
  },
  {
    slug: 'rust-to-typescript',
    title: 'Catch a Rust API change in TypeScript',
    summary:
      'Rename a field in Rust and let the generated client find every dashboard view that still reads it.',
    topic: 'Developer tools',
    cover: 'types',
    guide: { title: 'Generate a dashboard client', href: '/docs/build/dashboard-client' },
    body: (
      <>
        <p>
          An issue tracker has a list view, a detail panel and a search result. Each reads{' '}
          <code>issue.title</code>. You decide to rename the field to <code>summary</code>. The Rust tests
          pass, but the search result now renders a blank line.
        </p>
        <h2>Start with the response type</h2>
        <p>
          When a dashboard keeps a separate handwritten interface, a Rust rename leaves that interface
          untouched. Floor can generate the TypeScript definition from the response the backend actually
          registers.
        </p>
        <pre>
          <code>
            {
              'use floor::prelude::*;\n\n#[derive(Serialize, Deserialize, Type)]\npub struct Issue {\n    pub id: i64,\n    pub summary: String,\n}'
            }
          </code>
        </pre>
        <p>
          Derive <code>Type</code> on the data your routes exchange. Once a route returns this type, run the
          backend binary with the output path for your frontend.
        </p>
        <pre>
          <code>cargo run -- --ts web/src/floor.gen.ts</code>
        </pre>
        <p>
          This invocation writes the client and exits. For a project with a <code>web/</code> directory,{' '}
          <code>floor dev</code> refreshes that file as you edit.
        </p>
        <h2>Follow the compiler back to the view</h2>
        <p>
          Suppose the handler lives at <code>GET /api/issues/&#123;id&#125;</code>. The path parameter becomes
          a named level in the generated client.
        </p>
        <pre>
          <code>
            {
              "import { api } from './floor.gen'\n\nconst issue = await api.issues.$id.get(42)\nconsole.log(issue.summary)"
            }
          </code>
        </pre>
        <p>
          Run the frontend type checker after regenerating the client. It can find remaining reads of{' '}
          <code>issue.title</code> wherever TypeScript still knows the response type. Casting to{' '}
          <code>any</code> or copying the old interface into a view loses that check.
        </p>
        <h2>Keep the change reviewable</h2>
        <p>
          Commit the generated client alongside the handler and the updated views. Reviewers can see the wire
          format change alongside its callers. Already deployed clients still expect the old field, so
          consider returning both names temporarily if you can’t upgrade those clients together.
        </p>
      </>
    ),
  },
  {
    slug: 'investigate-a-deploy-with-mcp',
    title: 'Debug a release from your editor with MCP',
    summary:
      'Use a read-only connection to compare two releases, check logs and test a theory about a regression.',
    topic: 'AI tools',
    cover: 'agents',
    guide: { title: 'Connect an editor over MCP', href: '/docs/build/mcp' },
    body: (
      <>
        <p>
          The search page started timing out this morning. The last deployment is an obvious suspect, but the
          team also imported a large batch of issues overnight. A useful first question is whether the errors
          started before or after the release.
        </p>
        <h2>Connect with read access</h2>
        <p>
          Floor exposes an MCP endpoint at <code>/mcp</code>. Run this command to print the configuration for
          your tools using the address of your Floor instance.
        </p>
        <pre>
          <code>floor mcp config</code>
        </pre>
        <p>
          For example, the hosted endpoint works with Claude Code using the following command. Open its MCP
          settings to authenticate, and select read-only access for this investigation.
        </p>
        <pre>
          <code>claude mcp add --transport http floor https://app.usefloor.dev/mcp</code>
        </pre>
        <p>
          Ask the assistant to call <code>whoami</code> and confirm which account and project it can see. If
          you use a personal token, restrict it to read access and the project you’re investigating.
        </p>
        <h2>Give the assistant a narrow question</h2>
        <blockquote>
          For the Orbit project, find the last two deployments. Compare search timeouts during the 15 minutes
          before and after the latest release. Include the deployment IDs, time zone and log timestamps. Flag
          any missing data.
        </blockquote>
        <p>
          The assistant can use <code>list_deployments</code> and <code>get_deployment</code> to establish the
          timeline, then <code>search_logs</code> and <code>query_metrics</code> to look for changes. Ask for
          request counts too. Ten errors in a hundred requests tell a different story from ten in a million.
        </p>
        <h2>Try to disprove the theory</h2>
        <p>
          If the first timeout predates the deploy, look at the import window. If errors started after the
          deploy, compare the search handler and query changes between commits. Keep the evidence separate
          from the assistant’s explanation. A matching timestamp is a lead, and a reproducible slow query is a
          much better basis for a fix.
        </p>
      </>
    ),
  },
  {
    slug: 'simulate-an-mqtt-device',
    title: 'Test a device dashboard before the hardware arrives',
    summary: 'Exercise enrollment, telemetry and missing acknowledgments with a local MQTT simulator.',
    topic: 'Devices',
    cover: 'sensors',
    guide: { title: 'Connect devices with MQTT', href: '/docs/services/devices-and-mqtt' },
    body: (
      <>
        <p>
          A dashboard mockup usually shows the easy state. The sensor is online, the last reading is fresh and
          every command succeeds. The most useful screens to test are the ones a happy-path mock leaves out.
        </p>
        <h2>Give the simulator a real identity</h2>
        <p>
          Use a local Floor instance with a development project. In this example the project is{' '}
          <code>lab</code>. Replace that slug with yours, then start a simulated device with a recognizable
          hardware ID.
        </p>
        <pre>
          <code>floor devices simulate lab --hardware-id SENSOR-07 --stay 60 --health-every 5</code>
        </pre>
        <p>
          The simulator generates a key, claims the device, waits for approval and connects over MQTT. It
          speaks plain MQTT, so run this exercise against your local Floor. Without automatic approval the
          device first appears in the waiting list.
        </p>
        <pre>
          <code>
            {'floor devices list --project lab --status pending\nfloor devices approve lab/SENSOR-07'}
          </code>
        </pre>
        <p>
          Before approving, compare the key fingerprint in the waiting list with the one the simulator prints.
          The dashboard should distinguish a device waiting to join from an approved device that has gone
          offline.
        </p>
        <h2>Make a command fail two different ways</h2>
        <p>
          While the simulator is connected, send a command named <code>fail</code>. It reports a failure. Then
          try <code>ignore</code>. That command gets no reply. These outcomes deserve different messages. In
          the first case the operator knows the command failed. In the second the outcome is still unknown.
        </p>
        <h2>Let the connection expire</h2>
        <p>
          After the minute ends, leave the dashboard open. Check whether the last reading still looks current.
          A timestamp next to the value gives an operator a way to recognize stale data even before the
          connection indicator changes.
        </p>
      </>
    ),
  },
  {
    slug: 'check-postgres-queries-offline',
    title: 'Check Postgres queries in a build without a database',
    summary: 'Keep SQLx query metadata alongside your migrations so a release build can check SQL offline.',
    topic: 'Postgres',
    cover: 'offline',
    guide: { title: 'Work with Postgres', href: '/docs/build/database' },
    body: (
      <>
        <p>
          You add a <code>due_at</code> column, update the query that loads issues, and run the app locally.
          It works. The release build fails because the compiler can’t find a database to describe the new
          query.
        </p>
        <h2>What the compiler needs</h2>
        <p>
          A checked SQLx macro such as <code>query!</code> uses the schema to verify the query and infer its
          result types at build time. During development, <code>floor dev</code> can use your development
          database. A release build can read saved query metadata instead.
        </p>
        <pre>
          <code>floor prepare</code>
        </pre>
        <p>
          Run this from the backend crate. Floor applies the SQL migrations to the development database,
          checks queries in the library, binary and tests, then writes the metadata to <code>.sqlx/</code>.
          Commit that directory with the migration and query changes.
        </p>
        <h2>Try the offline path yourself</h2>
        <pre>
          <code>SQLX_OFFLINE=true cargo check --all-targets</code>
        </pre>
        <p>
          That shell command asks SQLx to use the saved metadata. Floor sets the same environment variable
          when deploying a crate with <code>.sqlx/</code>. Your running app still needs a database, and
          integration tests that execute SQL still need one too.
        </p>
        <h2>When a new table is missing</h2>
        <p>
          Two details can save a debugging session. A development server that was already running when you
          added a migration may need a restart or another <code>floor prepare</code>. And only SQL migrations
          run before the check. If a Rust migration creates a table that checked queries depend on, move the
          table definition into a SQL migration.
        </p>
        <p>
          Make refreshing the metadata part of reviewing a query change. It gives the next developer and the
          build server the same description of the query you tested.
        </p>
      </>
    ),
  },
];
