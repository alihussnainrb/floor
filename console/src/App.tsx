import { lazy, Suspense } from 'react'
import type * as React from 'react'
import { Navigate, Outlet, Route, Routes, useLocation, useParams } from 'react-router'

import { AuthLayout } from '@/components/AuthLayout'
import { AppShell } from '@/components/layout/AppShell'
import { Button } from '@/components/ui/button'
import { ApiError } from '@/lib/api'
import { Titled } from '@/components/layout/Titled'
import { useAuth } from '@/lib/auth'
import { paths } from '@/lib/paths'
import { useConsoleConfig, useMe, useSuperAdmin } from '@/lib/queries'
import { inAdmin } from '@/lib/nav'
import { adminOrigin, appOrigin, onAdminHost, setConsoleConfig } from '@/lib/hosts'
import { DatabasesTab } from '@/pages/data/DatabasesTab'
import { SqlEditor } from '@/pages/data/SqlEditor'
import { FilesTab, JobsTab, QueuesTab } from '@/pages/data/StorageTab'
import { DeploymentDetail } from '@/pages/deploys/DeploymentDetail'
import { DeploysList } from '@/pages/deploys/DeploysList'
import { FunctionCallPage } from '@/pages/functions/FunctionCall'
import { FunctionsPage } from '@/pages/functions/Functions'
import { DeviceDetail } from '@/pages/devices/DeviceDetail'
import { Rules } from '@/pages/devices/Rules'
import { Telemetry } from '@/pages/devices/Telemetry'
import { Types } from '@/pages/devices/Types'
import { DevicesFleet } from '@/pages/devices/DevicesFleet'
import { Provisioning } from '@/pages/devices/Provisioning'
import { Backups } from '@/pages/floor/Backups'
import { AccessRequestPage, EarlyAccess } from '@/pages/admin/EarlyAccess'
import { FeatureRequests } from '@/pages/floor/FeatureRequests'
import { RateLimits } from '@/pages/floor/RateLimits'
import { PackageDetailPage } from '@/pages/floor/PackageDetail'
import { Packages } from '@/pages/floor/Packages'
import { Overview } from '@/pages/admin/Overview'
import { Usage } from '@/pages/admin/Usage'
import { TeamPage, Teams } from '@/pages/admin/Teams'
import { Gateway } from '@/pages/floor/Gateway'
import { NewProject } from '@/pages/floor/NewProject'
import { People } from '@/pages/admin/People'
import { Resources } from '@/pages/admin/Resources'
import { AiAllow, AiAllowNeedsAccount } from '@/pages/ai/AiAllow'
import { AiToolPage } from '@/pages/ai/AiToolPage'
import { AiToolsPage } from '@/pages/ai/AiToolsPage'
import { CliApprove } from '@/pages/CliApprove'
import { Team } from '@/pages/floor/Team'
import { TeamBillingPage } from '@/pages/team/Billing'
import { TeamUsagePage } from '@/pages/team/Usage'
import { AdminBilling } from '@/pages/admin/Billing'
import { TeamHome } from '@/pages/floor/TeamHome'
import { UserDetail } from '@/pages/identity/UserDetail'
import { Login } from '@/pages/Login'
import { AdminSignIn, AdminWelcome } from '@/pages/AdminSignIn'
import { SuperUsers } from '@/pages/admin/SuperUsers'

// MapLibre is large: only the map page loads it.
const DeviceConnect = lazy(() => import('@/pages/devices/DeviceConnect').then((m) => ({ default: m.DeviceConnect })))
const DeviceScreen = lazy(() => import('@/pages/devices/DeviceScreen').then((m) => ({ default: m.DeviceScreen })))
const FleetMap = lazy(() => import('@/pages/devices/FleetMap').then((m) => ({ default: m.FleetMap })))
import { AuthKeys } from '@/pages/auth/AuthKeys'
import { AuthOrg } from '@/pages/auth/AuthOrg'
import { AuthOrgSettings } from '@/pages/auth/AuthOrgSettings'
import { AuthOrgs } from '@/pages/auth/AuthOrgs'
import { AuthPermissions } from '@/pages/auth/AuthPermissions'
import { AuthRole } from '@/pages/auth/AuthRole'
import { AuthRoleChanges } from '@/pages/auth/AuthRoleChanges'
import { AuthAppRoles, AuthRoles } from '@/pages/auth/AuthRoles'
import { AuthMessages } from '@/pages/auth/AuthMessages'
import { AuthMethods } from '@/pages/auth/AuthMethods'
import { AuthSignups } from '@/pages/auth/AuthSignups'
import { AuthUsers } from '@/pages/auth/AuthUsers'
import { MediaCameras } from '@/pages/media/MediaCameras'
import { EmailTab } from '@/pages/messaging/EmailTab'
import { MessageLogTab } from '@/pages/messaging/MessageLogTab'
import { ProvidersTab } from '@/pages/messaging/ProvidersTab'
import { ProviderForm, ProviderNew } from '@/pages/messaging/ProviderPage'
import { TemplatePage, TemplatesTab } from '@/pages/messaging/TemplatesTab'
import { NotFound } from '@/pages/NotFound'
import { Onboard } from '@/pages/Onboard'
import { AlertsTab } from '@/pages/observability/AlertsTab'
import { LogsTab } from '@/pages/observability/LogsTab'
import { ProductSignIn } from '@/pages/ProductSignIn'
import { Access } from '@/pages/project/Access'
import { Environments } from '@/pages/project/Environments'
import { ProjectHome } from '@/pages/project/ProjectHome'
import { Settings } from '@/pages/project/Settings'
import { Variables } from '@/pages/project/Variables'
import { ReleaseRollout } from '@/pages/releases/ReleaseRollout'
import { ReleasesList } from '@/pages/releases/ReleasesList'
import { AuditTab } from '@/pages/settings/AuditTab'
import { PlatformTab } from '@/pages/settings/PlatformTab'
import { SignInPage } from '@/pages/settings/SignInTab'
import { TokensPage } from '@/pages/settings/TokensTab'
import { WebhookPage } from '@/pages/webhooks/WebhookPage'
import { Webhooks } from '@/pages/webhooks/Webhooks'
import { Starting, Unreachable } from '@/pages/Starting'
import { Welcome } from '@/pages/Welcome'


function RequireAuth({ children }: { children: React.ReactNode }) {
  const { token } = useAuth()
  const location = useLocation()
  if (!token) {
    // The admin panel has its own sign-in, for super users.
    const to = onAdminHost() || inAdmin(location.pathname) ? paths.adminSignIn : '/login'
    return <Navigate to={to} replace state={{ from: location.pathname + location.search }} />
  }
  // A super user's session that hasn't had its second factor yet finishes signing in first.
  // An AI tool's sign-in waits for an account in a team: say so, rather than drop it.
  if (token.startsWith('fsu_') && location.pathname === paths.aiAllow) return <AiAllowNeedsAccount />
  if (token.startsWith('fsu_') && !inAdmin(location.pathname)) return <Navigate to={paths.admin} replace />
  return <SignedIn>{children}</SignedIn>
}

/** Who's signed in decides what they may open: wait for it (one request, then cached). */
function SignedIn({ children }: { children: React.ReactNode }) {
  const { token } = useAuth()
  const me = useMe()
  const location = useLocation()
  if (me.isPending) return <Starting />
  // A suspended team's people are refused everything, their own account included.
  if (me.error instanceof ApiError && me.error.status === 403) {
    if (token?.startsWith('fsu_')) return <Navigate to={paths.adminSignIn} replace state={{ from: location.pathname }} />
    return <Refused message={me.error.message} />
  }
  if (!me.data) return <Unreachable error={me.error} retry={me.refetch} busy={me.isFetching} />
  const user = me.data?.kind === 'user' ? me.data.user : null
  if (user && !user.operator && user.customer) {
    // A customer without a team finishes onboarding first; Floor's own pages are its super admins'.
    if (!user.org) return <Navigate to={paths.onboard} replace />
    const theirs =
      [paths.home, paths.newProject, paths.signIn, paths.tokens, paths.team, paths.usage, paths.billing, paths.cli, paths.aiAllow, paths.aiTools].includes(location.pathname) ||
      location.pathname.startsWith('/p/') ||
      location.pathname.startsWith(`${paths.aiTools}/`)
    if (!theirs) {
      // The admin host is its super admins' (and the account pages'): a customer is on the app.
      if (onAdminHost()) {
        window.location.replace(appOrigin())
        return null
      }
      return <Navigate to={paths.home} replace />
    }
  }
  return children
}

function Refused({ message }: { message: string }) {
  const { signOut } = useAuth()
  return (
    <AuthLayout logo>
      <div className="flex flex-col gap-3">
        <h1 className="m-0 text-[22px] font-medium tracking-[-0.01em]">You can't use the console right now</h1>
        <p className="m-0 text-subtle">{message.charAt(0).toUpperCase() + message.slice(1)}.</p>
        <Button variant="secondary" onClick={signOut} className="self-start">
          Sign out
        </Button>
      </div>
    </AuthLayout>
  )
}

/** The console's home: the projects (a customer's team's, or every one for super admins). */
function Home() {
  return <TeamHome />
}

/** The admin panel is its super admins'. */
function RequireSuperAdmin() {
  const superAdmin = useSuperAdmin()
  if (superAdmin === undefined) return null
  if (!superAdmin) {
    // On the admin host, send them to where the console they may use is.
    if (onAdminHost()) {
      window.location.replace(appOrigin())
      return null
    }
    return <Navigate to={paths.home} replace />
  }
  return <Outlet />
}

/** Floor's pages before the admin panel, at the top: /server, /people/…, /watch/alerts. */
const OLD_FLOOR_PAGES = ['/server', '/gateway', '/people', '/backups', '/jobs', '/packages', '/watch', '/audit']

function ToAdmin() {
  const location = useLocation()
  return <Navigate to={`${paths.admin}${location.pathname}${location.search}`} replace />
}

/** Old links (before projects had their own pages) go to the closest new page. */
function OldProjectLink() {
  const { slug = '' } = useParams()
  return <Navigate to={paths.projectSettings(slug)} replace />
}

/**
 * Keeps each host to its own pages. On admin_url's host: the admin panel and the account pages
 * (sign-in, invites, onboarding, CLI approval, your own tokens), and everything else sent to
 * the customer console. On the customer console: /admin sent to the admin host. No admin_url
 * (a self-hosted Floor, or floord didn't answer): nothing moves.
 */
function HostGate({ children }: { children: React.ReactNode }) {
  const cfg = useConsoleConfig()
  const location = useLocation()
  if (cfg.data) setConsoleConfig(cfg.data)
  if (!cfg.data) return cfg.isError ? children : <Starting />
  if (onAdminHost()) {
    if (location.pathname === '/') return <Navigate to={paths.admin} replace />
    const account = ['/login', '/welcome', '/onboard', '/cli', paths.tokens, paths.signIn]
    const stays =
      inAdmin(location.pathname) ||
      account.some((p) => location.pathname === p || location.pathname.startsWith(`${p}/`))
    if (!stays) {
      // Path, query and hash: invite and onboarding links carry their token in the hash.
      window.location.replace(`${appOrigin()}${location.pathname}${location.search}${location.hash}`)
      return null
    }
  } else {
    const admin = adminOrigin()
    if (admin && inAdmin(location.pathname)) {
      window.location.replace(`${admin}${location.pathname}${location.search}${location.hash}`)
      return null
    }
  }
  return children
}

export function App() {
  return (
    <HostGate>
      <Routes>
      <Route path="/login" element={<Login />} />
      <Route path="/admin/login" element={<AdminSignIn />} />
      <Route path="/admin/welcome" element={<AdminWelcome />} />
      <Route path="/welcome" element={<Welcome />} />
      <Route path="/welcome/:token" element={<Welcome />} />
      <Route path="/signin" element={<ProductSignIn />} />
      <Route path="/onboard" element={<Onboard />} />
      <Route
        path="/cli"
        element={
          <RequireAuth>
            <CliApprove />
          </RequireAuth>
        }
      />
      <Route
        path="/ai/allow"
        element={
          <RequireAuth>
            <AiAllow />
          </RequireAuth>
        }
      />
      <Route
        element={
          <RequireAuth>
            <AppShell />
          </RequireAuth>
        }
      >
        {/* The console: projects */}
        <Route index element={<Home />} />
        <Route path="new" element={<NewProject />} />
        <Route path="team" element={<Team />} />
        <Route path="usage" element={<TeamUsagePage />} />
        <Route path="billing" element={<TeamBillingPage />} />
        <Route path="ai-tools" element={<AiToolsPage />} />
        <Route path="ai-tools/:id" element={<AiToolPage />} />
        <Route path="settings/sign-in" element={<SignInPage />} />
        <Route path="settings/tokens" element={<TokensPage />} />

        {/* The admin panel: Floor itself, for its super admins */}
        <Route path="admin" element={<RequireSuperAdmin />}>
          <Route index element={<Overview />} />
          <Route path="server" element={<Resources />} />
          <Route path="usage" element={<Usage />} />
          <Route path="billing" element={<AdminBilling />} />
          <Route path="gateway" element={<Gateway />} />
          <Route path="people" element={<People />} />
          <Route path="people/early-access" element={<EarlyAccess />} />
          <Route path="people/early-access/:id" element={<AccessRequestPage />} />
          <Route path="feature-requests" element={<FeatureRequests />} />
          <Route path="limits" element={<RateLimits />} />
          <Route path="people/orgs" element={<Teams />} />
          <Route path="super-users" element={<SuperUsers />} />
          <Route path="people/orgs/:slug" element={<TeamPage />} />
          <Route path="people/:id" element={<UserDetail />} />
          <Route path="backups" element={<Backups />} />
          <Route path="packages" element={<Packages />} />
          <Route path="packages/view/:registry/:name" element={<PackageDetailPage />} />
          <Route
            path="jobs"
            element={
              <Titled title="Jobs" description="What Floor does on its own, and how every project's queues are doing.">
                <JobsTab />
              </Titled>
            }
          />
          <Route
            path="watch"
            element={
              <Titled title="Logs" description="From Floor itself and every project.">
                <LogsTab />
              </Titled>
            }
          />
          <Route path="watch/alerts" element={<AlertsTab />} />
          <Route
            path="audit"
            element={
              <Titled title="Audit log" description="Every change anyone made, and every change Floor refused.">
                <AuditTab />
              </Titled>
            }
          />
          <Route
            path="settings"
            element={
              <Titled title="Settings">
                <PlatformTab />
              </Titled>
            }
          />
        </Route>
        {/* Floor's pages from before the admin panel */}
        {OLD_FLOOR_PAGES.map((path) => (
          <Route key={path} path={`${path}/*`} element={<ToAdmin />} />
        ))}

        {/* A project */}
        <Route path="p/:slug">
          <Route index element={<ProjectHome />} />
          <Route path="fleet/devices" element={<DevicesFleet />} />
          <Route path="fleet/devices/:id" element={<DeviceDetail />} />
          <Route
            path="fleet/devices/:id/connect"
            element={
              <Suspense fallback={null}>
                <DeviceConnect />
              </Suspense>
            }
          />
          <Route
            path="fleet/devices/:id/screen"
            element={
              <Suspense fallback={null}>
                <DeviceScreen />
              </Suspense>
            }
          />
          <Route
            path="fleet/map"
            element={
              <Suspense fallback={<p className="m-0 text-muted-foreground">Loading the map…</p>}>
                <FleetMap />
              </Suspense>
            }
          />
          <Route path="fleet/releases" element={<ReleasesList />} />
          <Route path="fleet/releases/:id" element={<ReleaseRollout />} />
          <Route path="fleet/cameras" element={<MediaCameras />} />
          <Route path="fleet/types" element={<Types />} />
          <Route path="fleet/types/:kind" element={<Types />} />
          <Route path="fleet/telemetry" element={<Telemetry />} />
          <Route path="fleet/provisioning" element={<Provisioning />} />
          <Route path="code/deploys" element={<DeploysList />} />
          <Route path="code/deploys/:id" element={<DeploymentDetail />} />
          <Route path="code/functions" element={<FunctionsPage />} />
          <Route path="code/functions/:id" element={<FunctionCallPage />} />
          <Route
            path="data"
            element={<DatabasesTab />}
          />
          <Route path="data/sql" element={<SqlEditor />} />
          <Route path="data/files" element={<FilesTab />} />
          <Route path="data/queues" element={<QueuesTab />} />
          <Route path="auth" element={<AuthUsers />} />
          <Route path="auth/methods" element={<AuthMethods />} />
          <Route path="auth/signups" element={<AuthSignups />} />
          <Route path="auth/messages" element={<AuthMessages />} />
          <Route path="auth/keys" element={<AuthKeys />} />
          <Route path="auth/orgs" element={<AuthOrgs />} />
          <Route path="auth/orgs/settings" element={<AuthOrgSettings />} />
          <Route path="auth/orgs/:org" element={<AuthOrg />} />
          <Route path="auth/roles" element={<AuthRoles />} />
          <Route path="auth/roles/app" element={<AuthAppRoles />} />
          <Route path="auth/roles/permissions" element={<AuthPermissions />} />
          <Route path="auth/roles/changes" element={<AuthRoleChanges />} />
          <Route path="auth/roles/org/:role" element={<AuthRole />} />
          <Route path="messages" element={<ProvidersTab />} />
          <Route path="messages/providers/new" element={<ProviderNew />} />
          <Route path="messages/providers/new/:kind" element={<ProviderForm />} />
          <Route path="messages/providers/:id" element={<ProviderForm />} />
          <Route path="messages/templates" element={<TemplatesTab />} />
          <Route path="messages/templates/:name" element={<TemplatePage />} />
          <Route path="messages/log" element={<MessageLogTab />} />
          <Route path="messages/email" element={<EmailTab />} />
          <Route path="messages/webhooks" element={<Webhooks />} />
          {/* The log was a page of its own; old links land beside it. */}
          <Route path="messages/webhooks/deliveries" element={<Navigate to=".." relative="path" replace />} />
          <Route path="messages/webhooks/:id" element={<WebhookPage />} />
          <Route
            path="watch"
            element={
              <Titled title="Logs" description="Every line from this project's apps, its devices and floord about it.">
                <LogsTab />
              </Titled>
            }
          />
          <Route path="watch/alerts" element={<AlertsTab />} />
          <Route path="watch/rules" element={<Rules />} />
          <Route path="watch/rules/:name" element={<Rules />} />
          <Route path="settings" element={<Settings />} />
          <Route path="settings/environments" element={<Environments />} />
          <Route path="settings/variables" element={<Variables />} />
          <Route path="settings/access" element={<Access />} />
          <Route path="*" element={<NotFound />} />
        </Route>

        {/* Links from before projects had their own pages */}
        <Route path="projects" element={<Navigate to={paths.home} replace />} />
        <Route path="projects/:slug" element={<OldProjectLink />} />
        <Route path="identity/*" element={<Navigate to={paths.people} replace />} />
        <Route path="observability/*" element={<Navigate to={paths.watch} replace />} />
        <Route path="settings" element={<Navigate to={paths.settings} replace />} />
        <Route path="*" element={<NotFound />} />
      </Route>
      </Routes>
    </HostGate>
  )
}
