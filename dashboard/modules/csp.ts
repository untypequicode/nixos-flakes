// CSP du démon : `script-src 'self'`, aucun script en ligne. Nuxt écrit la configuration
// d'exécution dans un <script> en ligne ; on la déplace dans /nuxt-config.js (chargé de façon
// synchrone, donc avant le module d'entrée) au moment du prérendu, et on échoue si un autre
// script en ligne subsiste.
import { writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { defineNuxtModule } from 'nuxt/kit'

const INLINE_CONFIG = /<script>(window\.__NUXT__=[^<]*)<\/script>/
const INLINE_ANY = /<script(?![^>]*\bsrc=)(?![^>]*type="application\/json")[^>]*>/

export default defineNuxtModule({
  meta: { name: 'csp-sans-script-en-ligne' },
  setup(_options, nuxt) {
    if (nuxt.options.dev) return
    nuxt.hook('nitro:init', (nitro) => {
      let config: string | null = null
      nitro.hooks.hook('prerender:generate', (route) => {
        if (typeof route.contents !== 'string' || !route.fileName?.endsWith('.html')) return
        route.contents = route.contents.replace(INLINE_CONFIG, (_m, js: string) => {
          config = js
          return '<script src="/nuxt-config.js"></script>'
        })
        const left = INLINE_ANY.exec(route.contents)
        if (left) throw new Error(`script en ligne restant dans ${route.fileName} : ${left[0]}`)
      })
      nitro.hooks.hook('prerender:done', async () => {
        if (!config) throw new Error('configuration Nuxt en ligne introuvable dans le HTML prérendu')
        await writeFile(join(nitro.options.output.publicDir, 'nuxt-config.js'), `${config}\n`)
      })
    })
  },
})
