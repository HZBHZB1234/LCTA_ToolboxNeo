<script setup lang="ts">
import { computed } from "vue";
import type { Action, Config, Status } from "./bridge";

const props = defineProps<{ status: Status; form: Config; busy: boolean }>();
const emit = defineEmits<{ act: [action: Action] }>();
const domains = [
  ["游戏资源", "download.limbuscompanycdn.org", 0],
  ["三语原文", "downloadcommon.limbuscompanycdn.org", 0],
  ["音频资源", "downloadfmod.limbuscompanycdn.org", 0],
  ["游戏接口", "www.limbuscompanyapi.com", 1],
  ["游戏公告", "notice.limbuscompanyapi.com", 2],
] as const;
const rows = computed(() =>
  domains.map(([label, host, i]) => ({
    label,
    host,
    active: props.status.cdn?.current[host],
    pick: props.status.cdn?.results[i],
  })),
);
const pending = computed(() =>
  rows.value.some((row) => row.pick && row.active !== row.pick.ip),
);
const active = computed(() => rows.value.some((row) => row.active));
function updateTtl(event: Event) {
  const field = event.target as HTMLInputElement;
  if (
    field.value !== "" &&
    field.validity.valid &&
    Number.isFinite(field.valueAsNumber)
  )
    props.form.cdn_cache_hours = field.valueAsNumber;
  else field.value = String(props.form.cdn_cache_hours ?? 12);
}
</script>

<template>
  <section class="card rows cdn" aria-label="CDN 优选">
    <div>
      <h2>CDN 优选</h2>
      <p>
        预下载直接沿用系统代理和 hosts。这里可以单独测试下载节点和游戏接口。
      </p>
    </div>
    <div class="bar">
      <button class="primary" :disabled="busy" @click="emit('act', 'cdn_all')">
        一键全优选
      </button>
      <button :disabled="busy" @click="emit('act', 'cdn_cf')">
        Cloudflare 优选
      </button>
      <button :disabled="busy" @click="emit('act', 'cdn_front')">
        CloudFront 优选
      </button>
    </div>
    <p v-if="status.cdn?.error" role="alert">{{ status.cdn.error }}</p>
    <div v-if="active || pending" class="cdn-table">
      <small>用途与域名</small><small>受管 hosts</small><small>优选结果</small>
      <template v-for="r of rows" :key="r.host">
        <div>
          {{ r.label }}<small>{{ r.host }}</small>
        </div>
        <span class="mono">{{ r.active || "未设置" }}</span>
        <div v-if="r.pick" :title="new Date(r.pick.at).toLocaleString()">
          <span class="mono">{{ r.pick.ip }}</span>
          <small v-if="r.pick.speed != null"
            >{{ r.pick.speed.toFixed(2) }} MB/s · {{ r.pick.ms.toFixed(1) }} ms
            · 丢包 {{ ((r.pick.loss ?? 0) * 100).toFixed(0) }}%</small
          >
          <small v-else>中位延迟 {{ r.pick.ms.toFixed(1) }} ms</small>
        </div>
        <span v-else>未测速</span>
      </template>
    </div>
    <div v-if="active || pending" class="bar">
      <button
        :disabled="busy || !pending || !!status.cdn?.error"
        @click="emit('act', 'cdn_apply')"
      >
        写入 hosts
      </button>
      <button
        class="ghost"
        :disabled="busy || !active || !!status.cdn?.error"
        @click="emit('act', 'cdn_remove')"
      >
        移除 CDN 优选
      </button>
      <small v-if="pending">有结果尚未写入</small>
    </div>
    <details>
      <summary>
        高级设置
        <small v-if="form.cdn_on_launch"> · 已开启启动前优选</small>
        <small v-if="form.cdn_auto_apply"> · 已开启自动写入 hosts</small>
      </summary>
      <label class="line">
        <div class="grow">
          <b>启动前优选 CDN</b>
          <p>启动游戏时先检查缓存。缓存失效后重新测速，会消耗流量。</p>
        </div>
        <input
          class="switch"
          type="checkbox"
          aria-label="启动前优选 CDN"
          v-model="form.cdn_on_launch"
          :disabled="busy"
        />
      </label>
      <label class="line">
        <div class="grow">
          <b>优选后自动写入 hosts</b>
          <p>
            手动优选和启动前优选均生效。修改会影响系统，可能需要管理员授权。关闭后保留已写入的记录。
          </p>
        </div>
        <input
          class="switch"
          type="checkbox"
          aria-label="优选后自动写入 hosts"
          v-model="form.cdn_auto_apply"
          :disabled="busy"
        />
      </label>
      <label class="line">
        <div class="grow">
          <b>启动测速缓存（小时）</b>
          <p>设为 0 时，每次启动都重新测速。手动优选始终重新测试。</p>
        </div>
        <input
          type="number"
          aria-label="启动测速缓存（小时）"
          :disabled="busy"
          :value="form.cdn_cache_hours ?? 12"
          @change="updateTtl"
          step="any"
          min="0"
        />
      </label>
    </details>
  </section>
</template>
<style scoped>
.cdn {
  display: grid;
  gap: 14px;
  padding: 20px;
}
.cdn summary {
  cursor: pointer;
  padding-top: 14px;
  border-top: 1px solid var(--line);
}
.cdn h2 {
  margin: 0 0 5px;
}
.cdn .bar {
  flex-wrap: wrap;
  margin: 0;
}
.cdn-table {
  display: grid;
  grid-template-columns: minmax(0, 1.45fr) minmax(106px, 0.8fr) minmax(0, 1.2fr);
  gap: 10px 16px;
  align-items: center;
  font-size: 13px;
}
.cdn-table small {
  display: block;
  overflow-wrap: anywhere;
}
.cdn input[type="number"] {
  width: 92px;
}
.cdn .line {
  margin: 0;
  padding: 14px 0;
}
.cdn .line:last-child {
  padding-bottom: 0;
}
</style>
