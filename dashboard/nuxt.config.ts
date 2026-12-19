// Tableau de bord : SPA générée en statique (`nuxt generate` → .output/public), servie par le
// démon. Aucune ressource externe (CSP `default-src 'self'`), aucun script en ligne.
import tailwindcss from '@tailwindcss/vite'
import Icons from 'unplugin-icons/vite'
import { devProxy } from './dev-proxy'

const dev = process.argv.includes('dev')

export default defineNuxtConfig({
  compatibilityDate: '2026-06-01',
  ssr: false,
  devtools: { enabled: false },
  telemetry: false,
  // Prérendu reproductible (aucun manifeste d'application à invalider).
  buildId: 'tableau-de-bord',
  css: ['~/assets/main.css'],
  modules: ['./modules/csp'],
  app: {
    head: {
      htmlAttrs: { lang: 'fr' },
      title: 'Gestion des flakes',
      meta: [
        { name: 'viewport', content: 'width=device-width, initial-scale=1' },
        { name: 'color-scheme', content: 'light dark' },
      ],
      link: [{ rel: 'icon', type: 'image/svg+xml', href: '/favicon.svg' }],
      script: [{ src: '/theme.js' }],
    },
  },
  // Pas de payload ni de manifeste d'application à aller chercher.
  // entryImportMap : un <script type="importmap"> en ligne serait bloqué par la CSP.
  experimental: { appManifest: false, payloadExtraction: false, entryImportMap: false },
  features: { inlineStyles: false },
  typescript: {
    strict: true,
    typeCheck: false,
    tsConfig: { compilerOptions: { types: ['unplugin-icons/types/vue'] } },
  },
  vite: {
    plugins: [tailwindcss(), Icons({ compiler: 'vue3', autoInstall: false })],
  },
  nitro: { preset: 'static', devProxy: dev ? devProxy() : {} },
})
