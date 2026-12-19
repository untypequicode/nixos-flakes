// Changement de rôle d'un dépôt (Suivre / Ignorer / Définir comme système…).
import { api } from '~/utils/api'
import type { Repo, Role } from '~/utils/types'

export function useRepoRoles() {
  const live = useLive()
  const toasts = useToasts()
  const pending = ref<string | null>(null)

  async function setRole(repo: Repo, role: Role, attr?: string): Promise<boolean> {
    pending.value = repo.id
    try {
      await api.post<{ repo: Repo }>(`/api/repos/${repo.id}/role`, attr ? { role, attr } : { role })
      const msg: Record<Role, string> = {
        system: `${repo.name} est maintenant le dépôt système`,
        tracked: `${repo.name} est suivi`,
        detected: `${repo.name} n'est plus suivi`,
        ignored: `${repo.name} est ignoré`,
      }
      toasts.push({ tone: 'ok', title: msg[role] })
      await Promise.all([live.fetchRepos(), live.fetchStatus()])
      return true
    }
    catch (e) {
      toasts.error('Rôle inchangé', e)
      return false
    }
    finally {
      pending.value = null
    }
  }

  return { setRole, pending }
}
