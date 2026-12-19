<script setup lang="ts">
import type { NuxtError } from '#app'

const props = defineProps<{ error: NuxtError }>()
const notFound = computed(() => props.error.statusCode === 404)
useHead({ title: `${notFound.value ? 'Page introuvable' : 'Erreur'} · Gestion des flakes` })
</script>

<template>
  <main class="flex min-h-dvh items-center justify-center px-4">
    <div class="max-w-md text-center">
      <p class="tnum text-sm font-medium text-subtle">
        {{ error.statusCode }}
      </p>
      <h1 class="mt-1 text-xl font-semibold tracking-[-0.015em]">
        {{ notFound ? 'Cette page n\'existe pas' : 'Le tableau de bord a rencontré une erreur' }}
      </h1>
      <p class="mt-2 text-sm text-muted [overflow-wrap:anywhere]">
        {{ notFound ? 'Le lien est peut-être ancien.' : error.message }}
      </p>
      <button type="button" class="btn btn-primary mt-5" @click="clearError({ redirect: '/' })">
        Revenir à la vue d'ensemble
      </button>
    </div>
  </main>
</template>
