<script setup lang="ts">
import { computed, ref, watch } from "vue";
import type { Controller } from "./useGameEnhancement";
import type { Features } from "./bridge";
const props = defineProps<{ control: Controller }>(),
  c = props.control;
const ready = computed(() => c.real && c.editable);
const options = computed(() => c.session?.options);
const f = computed(() => options.value?.features ?? {});
const p = computed(() => c.session?.feedback?.panel);
const receipts = computed(() => c.session?.feedback?.receipts ?? {});
const zoom = ref(60),
  query = ref("");
watch(
  () => c.session?.sessionId,
  () => {
    zoom.value = f.value.zoomPercent ?? 60;
    query.value = String.fromCharCode(
      ...(f.value.keywordFilter ?? []).filter(Boolean),
    );
  },
  { immediate: true },
);
const items = [
  ["E03", "lockZoom", "锁定技能缩放", "战斗特写沿用默认变焦值"],
  ["E04", "zoomPercent", "技能缩放比例", "与缩放锁互斥，100% 保持原幅度"],
  ["E05", "combine", "合成饰品悬停", "材料、已选槽与候选项"],
  ["E06", "shop", "商店饰品悬停", "只读未售出的饰品"],
  ["E07", "hud", "战斗界面分组显隐", "五组节点与点击区域尚未核实，暂不可用"],
  ["E08", "autoFps", "Auto 帧率解限", "仅自动档，可能增加功耗"],
  ["E09", "units", "战斗单位查看", "打开单位详情，快照保留 6 秒"],
  ["E10", "markers", "探索标注", "仅渲染可见的交互特效"],
  ["E11", "minimap", "可见点位图", "仅玩家与可见标记，不含楼层地形"],
  ["A15", "battle", "回合提示", "根据战斗界面更新"],
  ["A16", "cards", "单位卡片", "补充护盾和原始速度"],
  ["A22", "buffs", "单位状态", "本次详情显示的层数和回合"],
  ["A23", "keywords", "状态词条检索", "枚举名，最多 60 条"],
  ["A26", "inventory", "持有物明细", "背包中滚动浏览过的物品"],
  ["B14", "exploration", "探索状态", "队长生命与精神读数"],
] as const;
const names: Record<string, string> = {
  E01: "精准胜率",
  E02: "镜头减震",
  ...Object.fromEntries(items.map(([id, , name]) => [id, name])),
};
function update(patch: Features) {
  if (!ready.value || !options.value) return;
  void c.request("apply", {
    ...options.value,
    features: { ...f.value, ...patch },
  });
}
const enabled = (key: keyof Features) =>
  key === "zoomPercent" ? f.value.zoomPercent != null : !!f.value[key];
function toggle(key: keyof Features, event: Event) {
  const on = !enabled(key);
  (event.target as HTMLInputElement).checked = !on;
  if (key === "lockZoom") update({ lockZoom: on, zoomPercent: null });
  else if (key === "zoomPercent")
    update({ lockZoom: false, zoomPercent: on ? zoom.value : null });
  else if (key === "markers") update({ markers: on ? 31 : 0 });
  else if (key === "keywords") {
    query.value = "";
    update({ keywords: on, keywordFilter: Array(32).fill(0) });
  } else update({ [key]: on });
}
function filter() {
  if (!/^[a-zA-Z0-9_]{0,32}$/.test(query.value)) return;
  update({
    keywordFilter: Array.from(query.value.padEnd(32, "\0"), (c) =>
      c.charCodeAt(0),
    ),
  });
}
function summary(id: string) {
  const r = receipts.value[id];
  if (!r) return "未开启";
  return r.error
    ? "不可用 · " + r.error
    : r.hits
      ? "命中 " + r.hits
      : "等待事件";
}
const points = computed(() => p.value?.map ?? []);
const bounds = computed(() => {
  const xs = points.value.map((t) => t.x),
    ys = points.value.map((t) => -t.y);
  const x = Math.min(...xs),
    y = Math.min(...ys),
    w = Math.max(...xs) - x,
    h = Math.max(...ys) - y;
  return [x - 12, y - 12, w + 24, h + 24].join(" ");
});
const exportUrl = computed(() =>
  p.value?.unit
    ? "data:application/json;charset=utf-8," +
      encodeURIComponent(JSON.stringify(p.value.unit, null, 2))
    : "",
);
const types = ["宝箱", "出入口", "机关与标识", "其他", "NPC"];
</script>
<template>
  <section class="card modules">
    <h2>
      游戏显示与只读信息<small>{{
        ready ? "开关直接应用到当前会话" : "实机会话就绪后可用"
      }}</small>
    </h2>
    <p>
      饰品、战况和探索信息显示在此面板。每项开关代表已接收的配置，命中数来自宿主回调。
    </p>
    <div class="grid">
      <div v-for="[id, key, title, hint] in items" :key="id" class="module">
        <label>
          <span
            ><b>{{ title }}</b
            ><small>{{ hint }}</small></span
          >
          <input
            type="checkbox"
            class="switch"
            :aria-label="title"
            :disabled="!ready || id === 'E07'"
            :checked="enabled(key)"
            @change="toggle(key, $event)"
          />
        </label>
        <div v-if="key === 'zoomPercent' && enabled(key)" class="extra">
          <input
            type="range"
            aria-label="变焦百分比"
            :disabled="!ready"
            min="0"
            max="150"
            step="5"
            v-model.number="zoom"
            @change="update({ zoomPercent: zoom })"
          />{{ zoom }}%
        </div>
        <div v-if="key === 'markers' && enabled(key)" class="extra">
          <button
            v-for="(t, i) in types"
            :key="t"
            :disabled="!ready"
            :aria-pressed="!!((f.markers ?? 0) & (1 << i))"
            @click="update({ markers: (f.markers ?? 0) ^ (1 << i) })"
          >
            {{ t }}
          </button>
        </div>
        <form
          v-if="key === 'keywords' && enabled(key)"
          class="extra"
          @submit.prevent="filter"
        >
          <input
            v-model="query"
            aria-label="枚举名"
            maxlength="32"
            pattern="[a-zA-Z0-9_]*"
            @keydown.esc="($event.target as HTMLInputElement).blur()"
          /><button :disabled="!ready">检索</button>
        </form>
        <small v-if="receipts[id]" :class="{ warn: receipts[id]?.error }">{{
          summary(id)
        }}</small>
      </div>
    </div>
    <div
      class="journal"
      v-if="Object.keys(receipts).length"
      aria-label="功能日志"
    >
      <span
        v-for="(_, id) in receipts"
        :key="id"
        :class="{ warn: receipts[id]?.error }"
        >{{ names[id] ?? id }} · {{ summary(id) }}</span
      >
    </div>
    <div v-if="c.real && c.live && p" class="readings">
      <article v-if="p.gift">
        <b
          >{{ p.gift.shop ? "商店" : "合成" }} · {{ p.gift.name }} · 阶级
          {{ p.gift.tier }} · +{{ p.gift.level }}</b
        >
        <p>{{ p.gift.description }}</p>
      </article>
      <article v-if="p.turn != null">战斗第 {{ p.turn }} 回合</article>
      <article v-if="p.unit">
        <b
          >{{ ["我方", "敌方"][p.unit.faction] ?? "未知阵营" }} #{{
            p.unit.id
          }}</b
        >
        · HP {{ p.unit.hp }} / {{ p.unit.max_hp }} · SP {{ p.unit.sp }} /
        {{ p.unit.max_sp }}
        <span v-if="f.cards">
          · 护盾 {{ p.unit.shield ?? "—" }} · 速度
          {{ p.unit.speed ?? "—" }}</span
        >
        <small>采样至宿主回执 {{ p.unit.age_ms }} ms</small>
        <a v-if="f.units" download="neo-unit.json" :href="exportUrl"
          >导出单位快照</a
        >
      </article>
      <article v-if="p.buffs?.length">
        <span v-for="b in p.buffs" :key="b.name"
          >{{ b.name }} · {{ b.stack }} 层 · {{ b.turn }} 回合　</span
        >
      </article>
      <article v-if="f.keywords">
        {{ p.keywords?.join(" · ") || "没有匹配的词条" }}
      </article>
      <article v-if="p.inventory?.length">
        <span v-for="[id, n] in p.inventory" :key="id"
          >#{{ id }} × {{ n }}　</span
        >
      </article>
      <article v-if="p.exploration">{{ p.exploration }}</article>
      <article v-if="points.length">
        <svg v-if="f.minimap" :viewBox="bounds" aria-label="可见点位图">
          <circle
            v-for="(t, i) in points"
            :key="i"
            :cx="t.x"
            :cy="-t.y"
            :r="t.kind ? 2 : 3"
            :fill="t.kind ? 'var(--accent)' : 'var(--fg)'"
          />
        </svg>
        <span v-for="(t, i) in points" :key="i"
          >{{ t.kind ? types[Math.log2(t.kind)] : "玩家" }} ({{ t.x / 10 }},
          {{ t.y / 10 }})　</span
        >
      </article>
    </div>
  </section>
</template>
<style scoped>
.modules h2,
.module label,
.extra,
.journal {
  display: flex;
  align-items: center;
  gap: 10px;
  justify-content: space-between;
  flex-wrap: wrap;
}
.modules p,
.modules small,
.journal {
  font-size: 12px;
  color: var(--muted);
  font-weight: 400;
}
.modules p {
  margin: 6px 0;
}
.modules small {
  display: block;
}
.grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(260px, 100%), 1fr));
  column-gap: 24px;
  margin-top: 12px;
}
.module {
  border-top: 1px solid var(--line);
  padding: 12px 0;
}
.module label {
  flex-wrap: nowrap;
}
.module b {
  font-size: 14px;
  font-weight: 500;
}
.extra {
  justify-content: flex-start;
  margin-top: 8px;
  gap: 6px;
}
.extra input {
  flex: 1;
  min-width: 0;
  accent-color: var(--accent);
}
.extra button {
  font-size: 12px;
  padding: 4px 7px;
}
.extra button[aria-pressed="true"],
a {
  color: var(--accent);
}
.journal,
article {
  margin-top: 10px;
  border-radius: 10px;
  background: var(--bg);
  padding: 12px;
  overflow-wrap: anywhere;
  justify-content: flex-start;
}
.warn {
  color: var(--warning) !important;
}
svg {
  display: block;
  width: 100%;
  height: 160px;
}
</style>
