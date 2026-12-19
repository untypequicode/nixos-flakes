<script setup lang="ts">
import { TooltipProvider } from 'reka-ui'

const live = useLive()
useTheme()
</script>

<template>
  <TooltipProvider :delay-duration="350">
    <SessionExpired v-if="live.state.connection === 'unauthorized'" />
    <NuxtLayout v-else>
      <NuxtPage />
    </NuxtLayout>
    <AppToasts />
  </TooltipProvider>
</template>
