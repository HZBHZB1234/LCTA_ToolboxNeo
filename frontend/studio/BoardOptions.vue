<script setup lang="ts">
import { computed } from "vue";
import {
  LayoutGrid,
  Orbit,
  X,
  Settings2,
  ArrowRight,
  RotateCcw,
  Check,
  EyeOff,
  Eye,
} from "lucide-vue-next";
import { type useBoard, tones, type CircuitCard } from "./board";
import Overlay from "../Overlay.vue";
import ProviderLogo from "../ProviderLogo.vue";
const props = defineProps<{
  board: ReturnType<typeof useBoard>;
  cards: CircuitCard[];
  busy: boolean;
}>();
const emit = defineEmits<{ routes: [id: string] }>();
const { plan, edit, configuring, visible, custom, arrange, reset, persist } =
  props.board;
const picked = computed(() => props.cards.find((c) => c.id === edit.value));
function closeConfig() {
  configuring.value = false;
  persist();
}
</script>
<template>
  <Overlay :open="configuring" label="自定义画布" @close="closeConfig">
    <section class="modal layout-dialog">
      <div class="bar">
        <h2 class="grow">自定义画布</h2>
        <button class="text" aria-label="关闭" @click="closeConfig">
          <X />
        </button>
      </div>
      <div class="bar layouts">
        <button :aria-pressed="plan.view === 'flow'" @click="arrange('flow')">
          <LayoutGrid />从左到右
        </button>
        <button :aria-pressed="plan.view === 'orbit'" @click="arrange('orbit')">
          <Orbit />环绕核心
        </button>
        <span class="grow" />
        <label class="bar" title="在卡片和动态栏中显示回传短句"
          >显示译文<input
            type="checkbox"
            class="switch"
            v-model="plan.showText"
        /></label>
        <label class="bar"
          >吸附网格<input type="checkbox" class="switch" v-model="plan.snap"
        /></label>
      </div>
      <div class="card-prefs">
        <div class="card-list">
          <div v-for="card of cards" class="bar" :key="card.id">
            <button
              class="text grow"
              :aria-pressed="edit === card.id"
              @click="edit = card.id"
            >
              <ProviderLogo v-if="card.brand" :kind="card.brand" />
              <component v-else :is="card.icon || Settings2" />
              <span class="trim">{{ custom(card.id).name || card.title }}</span>
            </button>
            <button
              class="text"
              :aria-label="
                (custom(card.id).hidden ? '显示 ' : '隐藏 ') + card.title
              "
              :disabled="!custom(card.id).hidden && visible.length === 1"
              @click="plan.cards[card.id].hidden = !custom(card.id).hidden"
            >
              <EyeOff v-if="custom(card.id).hidden" /><Eye v-else />
            </button>
          </div>
        </div>
        <div v-if="picked && plan.cards[edit]" class="card-options" :key="edit">
          <label
            >卡片名称<input
              maxlength="28"
              aria-label="卡片名称"
              v-model.trim="plan.cards[edit].name"
              :placeholder="picked.title"
          /></label>
          <label
            >宽度 · {{ custom(edit).size || 100 }}%<input
              type="range"
              min="80"
              max="155"
              step="5"
              @input="
                plan.cards[edit].size = Number(
                  ($event.target as HTMLInputElement).value,
                )
              "
              :value="custom(edit).size || 100"
              aria-label="卡片宽度"
          /></label>
          <span>标识色</span>
          <div class="swatches">
            <button
              v-for="(color, i) in tones"
              :key="i"
              :aria-pressed="(custom(edit).accent || '') === color"
              :aria-label="
                ['跟随主题', '蓝色', '青色', '紫色', '橙色', '粉色'][i]
              "
              @click="plan.cards[edit].accent = color"
              :style="{ background: color || 'var(--accent)' }"
            >
              <Check v-if="(custom(edit).accent || '') === color" />
            </button>
          </div>
          <button
            v-if="picked.group === 'worker'"
            :disabled="busy"
            class="text"
            @click="
              closeConfig();
              emit('routes', picked.id.replace('account-', ''));
            "
          >
            配置模型和并发<ArrowRight />
          </button>
          <button class="text" @click="plan.cards[edit] = {}">
            <RotateCcw />还原这张卡片
          </button>
        </div>
      </div>
      <p>
        拖动卡片移动位置，右键打开配置。按 Alt
        加方向键可以微调。隐藏只影响显示，不改变翻译行为。
      </p>
      <div class="bar end">
        <button class="text" @click="reset"><RotateCcw />恢复默认布局</button
        ><button class="primary" @click="closeConfig"><Check />完成</button>
      </div>
    </section>
  </Overlay>
</template>
