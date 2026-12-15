import { PageHeader } from '@/components/layout/PageHeader'
import { DeployVariablesCard } from '@/components/project/DeployVariablesCard'
import { SecretsCard } from '@/components/project/SecretsCard'
import { useProjectSlug } from '@/lib/scope'

/** Everything the project's code is given: values for its deploys, and values its apps read. */
export function Variables() {
  const slug = useProjectSlug() ?? ''
  return (
    <>
      <PageHeader
        title="Variables and secrets"
        description="For deploys: environment variables, applied on the next deploy. For apps: values read while they run. Secure values can't be read back."
      />
      <DeployVariablesCard slug={slug} />
      <SecretsCard slug={slug} />
    </>
  )
}
