<script setup lang="ts">
import { onMounted, onUnmounted, ref } from "vue";
import MainPage from "./pages/MainPage.vue";
import PopupPage from "./pages/PopupPage.vue";
import OverlayPage from "./pages/OverlayPage.vue";

type Route = "main" | "popup" | "overlay";

const route = ref<Route>("main");

function parseRoute() {
  const h = location.hash;
  if (h.startsWith("#/popup")) route.value = "popup";
  else if (h.startsWith("#/overlay")) route.value = "overlay";
  else route.value = "main";
}

onMounted(() => {
  parseRoute();
  window.addEventListener("hashchange", parseRoute);
});

onUnmounted(() => {
  window.removeEventListener("hashchange", parseRoute);
});
</script>

<template>
  <MainPage v-if="route === 'main'" />
  <PopupPage v-else-if="route === 'popup'" />
  <OverlayPage v-else />
</template>
