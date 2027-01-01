<script setup lang="ts">
import { nextTick, onDeactivated, ref, watch } from "vue";
import { Check, ChevronDown } from "lucide-vue-next";
import { canLogin, providers, type Provider } from "./providers";

const props = defineProps<{ available?: string[]; disabled: boolean }>();
const selected = defineModel<Provider>({ required: true });
const emit = defineEmits<{ login: [] }>();
const expanded = ref(false);
const trigger = ref<HTMLButtonElement>();
const menu = ref<HTMLElement>();

function close() {
  expanded.value = false;
}
function dismiss() {
  close();
  trigger.value?.focus({ preventScroll: true });
}
function blur(event: FocusEvent) {
  if (
    !(event.currentTarget as HTMLElement).contains(event.relatedTarget as Node)
  )
    close();
}
async function show() {
  expanded.value = true;
  await nextTick();
  menu.value
    ?.querySelector<HTMLButtonElement>('[aria-checked="true"]')
    ?.focus({ preventScroll: true });
}
function choose(id: Provider) {
  selected.value = id;
  dismiss();
}
function navigate(event: KeyboardEvent) {
  const { key } = event;
  if (!["ArrowUp", "ArrowDown", "Home", "End"].includes(key)) return;
  event.preventDefault();
  const items = [
    ...menu.value!.querySelectorAll<HTMLButtonElement>("button:enabled"),
  ];
  const current = items.findIndex((item) => item === document.activeElement);
  const step = key === "ArrowUp" ? -1 : 1;
  const index = (current + step + items.length) % items.length;
  items[key === "Home" ? 0 : key === "End" ? items.length - 1 : index]?.focus();
}
watch(() => props.disabled, close);
onDeactivated(close);
</script>

<template>
  <div class="login-split">
    <button class="primary login" :disabled="disabled" @click="emit('login')">
      <component :is="providers[selected].icon" aria-hidden="true" />
      {{ providers[selected].name }} 登录
    </button>
    <div @focusout="blur" @keydown.esc.stop.prevent="dismiss">
      <button
        ref="trigger"
        class="primary trigger"
        :disabled="disabled"
        aria-haspopup="menu"
        :aria-expanded="expanded"
        aria-label="选择登录方式"
        title="选择登录方式"
        @click="expanded ? close() : show()"
        @keydown.down.prevent="show"
        @keydown.up.prevent="show"
      >
        <ChevronDown aria-hidden="true" />
      </button>
      <div
        v-if="expanded"
        ref="menu"
        class="provider-menu"
        role="menu"
        aria-label="登录方式"
        @keydown="navigate"
        @keydown.tab="dismiss"
      >
        <button
          v-for="(provider, id) in providers"
          :key="id"
          role="menuitemradio"
          tabindex="-1"
          :aria-checked="selected === id"
          :disabled="!canLogin(id, available)"
          @click="choose(id)"
        >
          <component :is="provider.icon" aria-hidden="true" />
          {{ provider.name }}
          <Check v-if="selected === id" aria-hidden="true" />
          <small v-else-if="!canLogin(id, available)">未开放</small>
        </button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.login-split {
  position: relative;
  display: flex;
}
.login-split .primary {
  height: var(--action-height);
  gap: 11px;
}
.login-split svg {
  width: 18px;
  height: 18px;
  stroke-width: 2;
}
.login {
  width: 144px;
  border-radius: 7px 0 0 7px;
}
.trigger {
  position: relative;
  width: 43px;
  padding: 0;
  border-radius: 0 7px 7px 0;
}
.trigger::before {
  content: "";
  position: absolute;
  left: -1px;
  height: 52%;
  width: 1px;
  background: currentColor;
  opacity: 0.22;
}
.trigger[aria-expanded="true"] svg {
  transform: rotate(180deg);
}
.provider-menu {
  position: absolute;
  inset: calc(100% + 7px) 0 auto;
  display: grid;
  gap: 2px;
  padding: 5px;
  background: var(--card);
  border: 1px solid var(--stroke);
  border-radius: 10px;
  box-shadow:
    0 10px 32px #0003,
    0 2px 5px #0002;
}
.provider-menu button {
  justify-content: flex-start;
  height: 38px;
  gap: 11px;
  padding: 0 11px;
  border: none;
  font-weight: 500;
}
.provider-menu [aria-checked="true"] {
  background: color-mix(in srgb, var(--fg) 8%, var(--card));
  font-weight: 600;
}
.provider-menu button:not(:disabled):hover {
  background: var(--stroke);
}
.provider-menu button > :last-child:not(:first-child) {
  margin-left: auto;
}
@media (prefers-reduced-motion: no-preference) {
  .trigger svg {
    transition: transform 0.16s;
  }
  .provider-menu {
    animation: reveal 0.14s ease-out;
  }
  @keyframes reveal {
    from {
      opacity: 0;
      transform: translateY(-4px);
    }
  }
}
</style>
