import type { MapLayer, MapOwner } from '@/lib/api'

/** The map owners linked to a project: what its keys and layers are made under. */
export function projectOwners(owners: MapOwner[] | undefined, slug: string): Set<string> {
  return new Set((owners ?? []).filter((o) => o.project === slug).map((o) => o.id))
}

/**
 * What a project's map pages show: its own layers (their owner is linked to the project), then
 * the layers others share with every product. Without a project, every layer. `own` is false
 * for a layer the project only sees.
 */
export function layersFor(
  layers: MapLayer[],
  owners: MapOwner[] | undefined,
  slug: string | undefined,
): { layer: MapLayer; own: boolean }[] {
  if (!slug) return layers.map((layer) => ({ layer, own: true }))
  const mine = projectOwners(owners, slug)
  return [
    ...layers.filter((l) => mine.has(l.owner)).map((layer) => ({ layer, own: true })),
    ...layers.filter((l) => !mine.has(l.owner) && l.visibility !== 'private').map((layer) => ({ layer, own: false })),
  ]
}
