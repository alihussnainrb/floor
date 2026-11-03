import type * as React from 'react'
import { Navigate, Route, Routes, useLocation } from 'react-router'

import { AppShell } from '@/components/layout/AppShell'
import { useAuth } from '@/lib/auth'
import { sections } from '@/lib/sections'
import { ComingSoon } from '@/pages/ComingSoon'
import { Login } from '@/pages/Login'
import { NotFound } from '@/pages/NotFound'
import { Overview } from '@/pages/Overview'
import { ProjectDetail } from '@/pages/ProjectDetail'
import { ProjectsList } from '@/pages/ProjectsList'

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
