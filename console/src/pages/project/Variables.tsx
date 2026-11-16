import { PageHeader } from '@/components/layout/PageHeader'
import { DeployVariablesCard } from '@/components/project/DeployVariablesCard'
import { SecretsCard } from '@/components/project/SecretsCard'
import { useProjectSlug } from '@/lib/scope'

/** Everything the project's code is given: variables for its deploys, secrets for its apps. */
export function Variables() {
  const slug = useProjectSlug() ?? ''
  return (
    <>
      <PageHeader
        title="Variables and secrets"
        description="What this project's sites and apps get when they run. Values marked secret can't be read back."
      />
      <DeployVariablesCard slug={slug} />
      <SecretsCard slug={slug} />
    </>
  )
}
