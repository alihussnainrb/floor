import { notifyManager, useQueryClient } from '@tanstack/react-query'
import { useCallback, useSyncExternalStore } from 'react'

/**
 * When the page's refreshes fail but it still shows the last answers: since when (epoch ms), else
 * null. The first load failing is another thing: the page says that where the data would be.
 */
export function useNotUpdatingSince(): number | null {
  const cache = useQueryClient().getQueryCache()
  return useSyncExternalStore(
    useCallback((changed) => cache.subscribe(notifyManager.batchCalls(changed)), [cache]),
    () => {
      const stuck = cache.findAll({ type: 'active', predicate: (q) => q.state.status === 'error' && q.state.data !== undefined })
      return stuck.length ? Math.min(...stuck.map((q) => q.state.dataUpdatedAt)) : null
    },
    () => null,
  )
}
