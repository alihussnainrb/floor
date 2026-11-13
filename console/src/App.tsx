import { lazy, Suspense } from 'react'
import type * as React from 'react'
import { Navigate, Route, Routes, useLocation } from 'react-router'

import { AppShell } from '@/components/layout/AppShell'
import { useAuth } from '@/lib/auth'
import { sections } from '@/lib/sections'
import { ComingSoon } from '@/pages/ComingSoon'
import { DatabasesTab } from '@/pages/data/DatabasesTab'
import { DataLayout } from '@/pages/data/DataLayout'
import { StorageTab } from '@/pages/data/StorageTab'
import { EmailTab } from '@/pages/messaging/EmailTab'
import { MessageLogTab } from '@/pages/messaging/MessageLogTab'
import { NumbersTab } from '@/pages/messaging/NumbersTab'
import { TemplatesTab } from '@/pages/messaging/TemplatesTab'
import { DeliveriesTab } from '@/pages/webhooks/DeliveriesTab'
import { EndpointsTab } from '@/pages/webhooks/EndpointsTab'
import { DeviceDetail } from '@/pages/devices/DeviceDetail'
import { DevicesFleet } from '@/pages/devices/DevicesFleet'
import { IdentityLayout } from '@/pages/identity/IdentityLayout'
import { OrgsTab } from '@/pages/identity/OrgsTab'
import { RolesTab } from '@/pages/identity/RolesTab'
import { UserDetail } from '@/pages/identity/UserDetail'
import { UsersTab } from '@/pages/identity/UsersTab'
import { DeploymentDetail } from '@/pages/deploys/DeploymentDetail'
import { DeploysList } from '@/pages/deploys/DeploysList'
import { DeploysSetup } from '@/pages/deploys/DeploysSetup'
import { Login } from '@/pages/Login'
import { MapDataTab } from '@/pages/maps/MapDataTab'
import { MapKeysTab } from '@/pages/maps/MapKeysTab'
import { MapLayersTab } from '@/pages/maps/MapLayersTab'
import { MapLayout } from '@/pages/maps/MapLayout'
import { MediaCameras } from '@/pages/media/MediaCameras'
import { AlertsTab } from '@/pages/observability/AlertsTab'
import { LogsTab } from '@/pages/observability/LogsTab'
import { MetricsTab } from '@/pages/observability/MetricsTab'
import { ObservabilityLayout } from '@/pages/observability/ObservabilityLayout'
import { AuditTab } from '@/pages/settings/AuditTab'
import { PlatformTab } from '@/pages/settings/PlatformTab'
import { SettingsLayout } from '@/pages/settings/SettingsLayout'
import { TokensTab } from '@/pages/settings/TokensTab'
import { ReleaseRollout } from '@/pages/releases/ReleaseRollout'
import { ReleasesList } from '@/pages/releases/ReleasesList'
import { WorkerDetail } from '@/pages/workers/WorkerDetail'
import { WorkersList } from '@/pages/workers/WorkersList'
import { NotFound } from '@/pages/NotFound'
import { Overview } from '@/pages/Overview'
import { ProjectDetail } from '@/pages/ProjectDetail'
import { ProductSignIn } from '@/pages/ProductSignIn'
import { ProjectsList } from '@/pages/ProjectsList'
import { Welcome } from '@/pages/Welcome'

// MapLibre is large: the live map loads when it is opened.
const MapLiveTab = lazy(() => import('@/pages/maps/MapLiveTab').then((m) => ({ default: m.MapLiveTab })))

function RequireAuth({ children }: { children: React.ReactNode }) {
  const { token } = useAuth()
  const location = useLocation()
  if (!token) return <Navigate to="/login" replace state={{ from: location.pathname }} />
  return children
}

export function App() {
  return (
    <Routes>
      <Route path="/login" element={<Login />} />
      <Route path="/welcome" element={<Welcome />} />
      <Route path="/welcome/:token" element={<Welcome />} />
      <Route path="/signin" element={<ProductSignIn />} />
      <Route
        element={
          <RequireAuth>
            <AppShell />
          </RequireAuth>
        }
      >
        <Route index element={<Overview />} />
        <Route path="projects" element={<ProjectsList />} />
        <Route path="projects/:slug" element={<ProjectDetail />} />
        <Route path="identity" element={<IdentityLayout />}>
          <Route index element={<UsersTab />} />
          <Route path="orgs" element={<OrgsTab />} />
          <Route path="roles" element={<RolesTab />} />
        </Route>
        <Route path="identity/users/:id" element={<UserDetail />} />
        <Route path="devices" element={<DevicesFleet />} />
        <Route path="devices/:id" element={<DeviceDetail />} />
        <Route path="data" element={<DataLayout />}>
          <Route index element={<DatabasesTab />} />
          <Route path="storage" element={<StorageTab />} />
        </Route>
        <Route path="messaging" element={<NumbersTab />} />
        <Route path="messaging/templates" element={<TemplatesTab />} />
        <Route path="messaging/log" element={<MessageLogTab />} />
        <Route path="messaging/email" element={<EmailTab />} />
        <Route path="webhooks" element={<EndpointsTab />} />
        <Route path="webhooks/deliveries" element={<DeliveriesTab />} />
        <Route path="workers" element={<WorkersList />} />
        <Route path="workers/:slug/:name" element={<WorkerDetail />} />
        <Route path="media" element={<MediaCameras />} />
        <Route path="map" element={<MapLayout />}>
          <Route
            index
            element={
              <Suspense fallback={<p className="m-0 text-muted-foreground">Loading the map…</p>}>
                <MapLiveTab />
              </Suspense>
            }
          />
          <Route path="layers" element={<MapLayersTab />} />
          <Route path="keys" element={<MapKeysTab />} />
          <Route path="data" element={<MapDataTab />} />
        </Route>
        <Route path="releases" element={<ReleasesList />} />
        <Route path="releases/:slug/:id" element={<ReleaseRollout />} />
        <Route path="deploys" element={<DeploysList />} />
        <Route path="deploys/setup" element={<DeploysSetup />} />
        <Route path="deploys/:slug/:id" element={<DeploymentDetail />} />
        <Route path="observability" element={<ObservabilityLayout />}>
          <Route index element={<LogsTab />} />
          <Route path="metrics" element={<MetricsTab />} />
          <Route path="alerts" element={<AlertsTab />} />
        </Route>
        <Route path="settings" element={<SettingsLayout />}>
          <Route index element={<PlatformTab />} />
          <Route path="tokens" element={<TokensTab />} />
          <Route path="audit" element={<AuditTab />} />
        </Route>
        {sections
          .filter((s) => s.phase)
          .map((s) => (
            <Route key={s.id} path={s.path.slice(1)} element={<ComingSoon section={s} />} />
          ))}
        <Route path="*" element={<NotFound />} />
      </Route>
    </Routes>
  )
}
