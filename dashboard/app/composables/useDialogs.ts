// Dialogues globaux (ouverts depuis la vue d'ensemble, la palette ou un raccourci).
import { reactive } from 'vue'

const dialogs = reactive({
  palette: false,
  shortcuts: false,
  apply: false,
  upgrade: false,
  update: false,
  rollback: false,
  nav: false,
})

export type DialogName = keyof typeof dialogs

export function useDialogs() {
  return dialogs
}
