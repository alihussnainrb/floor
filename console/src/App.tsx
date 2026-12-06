import { lazy, Suspense } from 'react'
import type * as React from 'react'
import { Navigate, Route, Routes, useLocation, useParams } from 'react-router'

import { AuthLayout } from '@/components/AuthLayout'
import { AppShell } from '@/components/layout/AppShell'
import { Button } from '@/components/ui/button'
import { ApiError } from '@/lib/api'
import { Titled } from '@/components/layout/Titled'
import { useAuth } from '@/lib/auth'
import { paths } from '@/lib/paths'
import { useMe } from '@/lib/queries'
import { DatabasesTab } from '@/pages/data/DatabasesTab'
import { FilesTab, JobsTab, QueuesTab } from '@/pages/data/StorageTab'
import { DeploymentDetail } from '@/pages/deploys/DeploymentDetail'
import { DeploysList } from '@/pages/deploys/DeploysList'
import { DeviceDetail } from '@/pages/devices/DeviceDetail'
import { Rules } from '@/pages/devices/Rules'
import { Telemetry } from '@/pages/devices/Telemetry'
import { Types } from '@/pages/devices/Types'
import { DevicesFleet } from '@/pages/devices/DevicesFleet'
import { Provisioning } from '@/pages/devices/Provisioning'
import { Backups } from '@/pages/floor/Backups'
import { EarlyAccess } from '@/pages/floor/EarlyAccess'
import { PackageDetailPage } from '@/pages/floor/PackageDetail'
import { Packages } from '@/pages/floor/Packages'
import { FloorHome } from '@/pages/floor/FloorHome'
import { Gateway } from '@/pages/floor/Gateway'
import { NewProject } from '@/pages/floor/NewProject'
import { People } from '@/pages/floor/People'
import { Server } from '@/pages/floor/Server'
import { CliApprove } from '@/pages/CliApprove'
import { Team } from '@/pages/floor/Team'
import { TeamHome } from '@/pages/floor/TeamHome'
import { OrgsTab } from '@/pages/identity/OrgsTab'
import { UserDetail } from '@/pages/identity/UserDetail'
import { Login } from '@/pages/Login'
import { MapDataTab } from '@/pages/maps/MapDataTab'
import { MapKeysTab } from '@/pages/maps/MapKeysTab'
import { AuthKeys } from '@/pages/auth/AuthKeys'
import { AuthMessages } from '@/pages/auth/AuthMessages'
import { AuthMethods } from '@/pages/auth/AuthMethods'
import { AuthSignups } from '@/pages/auth/AuthSignups'
import { AuthUsers } from '@/pages/auth/AuthUsers'
import { MapLayersTab } from '@/pages/maps/MapLayersTab'
import { MediaCameras } from '@/pages/media/MediaCameras'
import { EmailTab } from '@/pages/messaging/EmailTab'
import { MessageLogTab } from '@/pages/messaging/MessageLogTab'
import { ProvidersTab } from '@/pages/messaging/ProvidersTab'
import { ProviderForm, ProviderNew } from '@/pages/messaging/ProviderPage'
import { TemplatesTab } from '@/pages/messaging/TemplatesTab'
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
import { SignInTab } from '@/pages/settings/SignInTab'
import { TokensPage } from '@/pages/settings/TokensTab'
import { DeliveriesTab } from '@/pages/webhooks/DeliveriesTab'
import { EndpointsTab } from '@/pages/webhooks/EndpointsTab'
import { Welcome } from '@/pages/Welcome'

// MapLibre is large: the live map loads when it is opened.
const MapLiveTab = lazy(() => import('@/pages/maps/MapLiveTab').then((m) => ({ default: m.MapLiveTab })))

function RequireAuth({ children }: { children: React.ReactNode }) {
  const { token } = useAuth()
  const location = useLocation()
  if (!token) return <Navigate to="/login" replace state={{ from: location.pathname }} />
  return <SignedIn>{children}</SignedIn>
}

/** Who's signed in decides what they may open: wait for it (one request, then cached). */
function SignedIn({ children }: { children: React.ReactNode }) {
  const me = useMe()
  const location = useLocation()
  if (me.isPending) return null
  // A suspended team's people are refused everything, their own account included.
  if (me.error instanceof ApiError && me.error.status === 403) return <Refused message={me.error.message} />
  const user = me.data?.kind === 'user' ? me.data.user : null
  if (user && !user.operator && user.customer) {
    // A customer without a team finishes onboarding first; Floor's own pages are its super admins'.
    if (!user.org) return <Navigate to={paths.onboard} replace />
    const theirs =
      [paths.home, paths.newProject, paths.signIn, paths.tokens, paths.team, paths.cli].includes(location.pathname) || location.pathname.startsWith('/p/')
    if (!theirs) return <Navigate to={paths.home} replace />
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

/** Floor itself for super admins; a customer's team for them. */
function Home() {
  const me = useMe()
  if (me.data?.kind === 'user' && !me.data.user.operator && me.data.user.customer) return <TeamHome />
  return <FloorHome />
}

/** Old links (before projects had their own pages) go to the closest new page. */
function OldProjectLink() {
  const { slug = '' } = useParams()
  return <Navigate to={paths.projectSettings(slug)} replace />
}

const map = (
  <Suspense fallback={<p className="m-0 text-muted-foreground">Loading the map…</p>}>
    <MapLiveTab />
  </Suspense>
)

export function App() {
  return (
    <Routes>
      <Route path="/login" element={<Login />} />
      <Route path="/welcome" element={<Welcome />} />
      <Route path="/welcome/:token" element={<Welcome />} />
      <Route path="/signin" element={<ProductSignIn />} />
      <Route path="/onboard" element={<Onboard />} />
      <Route
        element={
          <RequireAuth>
            <AppShell />
          </RequireAuth>
        }
      >
        {/* Floor itself */}
        <Route index element={<Home />} />
        <Route path="new" element={<NewProject />} />
        <Route path="team" element={<Team />} />
        <Route path="server" element={<Server />} />
        <Route path="gateway" element={<Gateway />} />
        <Route path="people" element={<People />} />
        <Route path="people/early-access" element={<EarlyAccess />} />
        <Route
          path="people/orgs"
          element={
            <Titled title="Teams" description="Each customer works in a team: its people, projects and usage. Super admins can open any of them.">
              <OrgsTab />
            </Titled>
          }
        />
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
          path="maps"
          element={
            <Titled title="Maps" description="The map data every project shares: tiles, place search and routes.">
              <MapDataTab />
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
        <Route
          path="watch/alerts"
          element={
            <Titled title="Alerts" description="Who hears about it when something goes wrong.">
              <AlertsTab />
            </Titled>
          }
        />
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
        <Route
          path="settings/sign-in"
          element={
            <Titled title="Sign-in" description="Your passkeys, and the other ways into this Floor.">
              <SignInTab />
            </Titled>
          }
        />
        <Route path="settings/tokens" element={<TokensPage />} />
        <Route path="cli" element={<CliApprove />} />

        {/* A project */}
        <Route path="p/:slug">
          <Route index element={<ProjectHome />} />
          <Route path="fleet/devices" element={<DevicesFleet />} />
          <Route path="fleet/devices/:id" element={<DeviceDetail />} />
          <Route path="fleet/releases" element={<ReleasesList />} />
          <Route path="fleet/releases/:id" element={<ReleaseRollout />} />
          <Route path="fleet/cameras" element={<MediaCameras />} />
          <Route path="fleet/types" element={<Types />} />
          <Route path="fleet/types/:kind" element={<Types />} />
          <Route path="fleet/telemetry" element={<Telemetry />} />
          <Route path="fleet/provisioning" element={<Provisioning />} />
          <Route path="code/deploys" element={<DeploysList />} />
          <Route path="code/deploys/:id" element={<DeploymentDetail />} />
          <Route
            path="data"
            element={
              <Titled title="Database and key-value" description="This project's database, device readings into tables, and key-value.">
                <DatabasesTab />
              </Titled>
            }
          />
          <Route
            path="data/files"
            element={
              <Titled title="Files" description="What this project keeps in storage, by folder.">
                <FilesTab />
              </Titled>
            }
          />
          <Route
            path="data/queues"
            element={
              <Titled title="Queues and schedules" description="Jobs that wait their turn, and jobs that run on a clock.">
                <QueuesTab />
              </Titled>
            }
          />
          <Route path="auth" element={<AuthUsers />} />
          <Route path="auth/methods" element={<AuthMethods />} />
          <Route path="auth/signups" element={<AuthSignups />} />
          <Route path="auth/messages" element={<AuthMessages />} />
          <Route path="auth/keys" element={<AuthKeys />} />
          <Route path="messages" element={<ProvidersTab />} />
          <Route path="messages/providers/new" element={<ProviderNew />} />
          <Route path="messages/providers/new/:kind" element={<ProviderForm />} />
          <Route path="messages/providers/:id" element={<ProviderForm />} />
          <Route path="messages/templates" element={<TemplatesTab />} />
          <Route path="messages/log" element={<MessageLogTab />} />
          <Route path="messages/email" element={<EmailTab />} />
          <Route path="messages/webhooks" element={<EndpointsTab />} />
          <Route path="messages/webhooks/deliveries" element={<DeliveriesTab />} />
          <Route
            path="map"
            element={
              <Titled title="Live map" description="This project's things on the map, live as they change.">
                {map}
              </Titled>
            }
          />
          <Route
            path="map/layers"
            element={
              <Titled title="Layers" description="How this project's things are drawn, and who can see them.">
                <MapLayersTab />
              </Titled>
            }
          />
          <Route
            path="map/keys"
            element={
              <Titled title="Map keys" description="What this project's apps use to draw maps, find places and plan routes.">
                <MapKeysTab />
              </Titled>
            }
          />
          <Route
            path="watch"
            element={
              <Titled title="Logs" description="From this project's apps and devices.">
                <LogsTab />
              </Titled>
            }
          />
          <Route
            path="watch/alerts"
            element={
              <Titled title="Alerts" description="Who hears about it when this project goes wrong.">
                <AlertsTab />
              </Titled>
            }
          />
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
        <Route path="*" element={<NotFound />} />
      </Route>
    </Routes>
  )
}
