import './index.css'
// The assistant's bridge to the page's components exists before the first one renders.
import '@/lib/agent'

import { MutationCache, QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { createBrowserRouter, RouterProvider } from 'react-router'

import { App } from '@/App'
import { ConfirmProvider } from '@/components/Confirm'
import { Toaster, toast } from '@/components/ui/toast'
import { ApiError, errorMessage } from '@/lib/api'
import { AuthProvider } from '@/lib/auth'
import { applyTheme } from '@/lib/theme'

// The saved theme goes on before anything draws.
applyTheme()

declare module '@tanstack/react-query' {
  interface Register {
    mutationMeta: {
      /** A toast when it worked: text, or text from the result and the variables. */
      success?: string | ((data: unknown, variables: unknown) => string)
      /** A toast when it failed, with this title (the error's message below it). */
      error?: string
    }
  }
}

const queryClient = new QueryClient({
  // One-click actions say what happened (`meta` on the mutation); forms show errors inline.
  mutationCache: new MutationCache({
    onSuccess: (data, variables, _ctx, mutation) => {
      const s = mutation.meta?.success
      if (s) toast.success(typeof s === 'function' ? s(data, variables) : s)
    },
    onError: (err, _variables, _ctx, mutation) => {
      if (mutation.meta?.error) toast.error(mutation.meta.error, errorMessage(err))
    },
  }),
  defaultOptions: {
    queries: {
      staleTime: 10_000,
      // Don't retry what won't change on retry (bad token, missing project).
      retry: (count, err) =>
        !(err instanceof ApiError && err.status >= 400 && err.status < 500) && count < 2,
    },
  },
})

// A data router, so pages can hold the user back from losing unsaved edits (useBlocker). The
// console's own routes are declared in <App>.
const router = createBrowserRouter([
  {
    path: '*',
    element: (
      <ConfirmProvider>
        <App />
        <Toaster />
      </ConfirmProvider>
    ),
  },
])

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <QueryClientProvider client={queryClient}>
      <AuthProvider>
        <RouterProvider router={router} />
      </AuthProvider>
    </QueryClientProvider>
  </StrictMode>,
)
