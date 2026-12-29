<script setup lang="ts">
import { ref, computed } from "vue";
import {
  ArrowUpRight,
  Check,
  CircleAlert,
  History,
  Search,
  X,
} from "lucide-vue-next";
import { titles, type Action, type Status } from "./bridge";
const props = defineProps<{
  history: Status["history"];
  time: (at: number) => string;
  busy: boolean;
}>();
defineEmits<{ open: [] }>();
const filter = ref("全部"),
  query = ref("");
const filters = ["全部", "已完成", "失败"];
const records = computed(() => {
  const key = query.value.trim().toLowerCase();
  return props.history.filter(
    (t) =>
      (filter.value === "全部" || t.ok === (filter.value === "已完成")) &&
      (!key ||
        [t.name, t.message, titles[t.name as Action]]
          .join(" ")
          .toLowerCase()
          .includes(key)),
  );
});
</script>
<template>
  <div class="page-head bar">
    <div class="grow">
      <h1>任务中心</h1>
      <p>显示最近 60 条本地任务记录。</p>
    </div>
    <button :disabled="busy" @click="$emit('open')">
      打开日志目录<ArrowUpRight />
    </button>
  </div>
  <div class="bar task-filter">
    <div class="tabs">
      <button
        v-for="t in filters"
        :key="t"
        :aria-pressed="filter === t"
        @click="filter = t"
      >
        {{ t }}
      </button>
    </div>
    <div class="grow" />
    <div class="field-with-icon">
      <Search /><input
        v-model="query"
        placeholder="搜索任务记录"
        aria-label="搜索任务记录"
      /><button
        class="text"
        v-if="query"
        aria-label="清除搜索"
        @click="query = ''"
      >
        <X />
      </button>
    </div>
  </div>
  <section class="rows flat">
    <div class="blank" v-if="!records.length">
      <History /><b>{{ history.length ? "没有匹配的任务" : "暂无历史记录" }}</b>
      <button
        class="text"
        v-if="history.length"
        @click="
          filter = '全部';
          query = '';
        "
      >
        清除筛选
      </button>
      <p v-else>获取汉化、翻译和启动结果会显示在这里。</p>
    </div>
    <div
      class="line ink-in"
      v-for="(t, i) in records"
      :key="t.at + '-' + t.name + i"
    >
      <Check v-if="t.ok" class="good" /><CircleAlert v-else class="danger" />
      <div class="grow wrap">
        <b>{{ titles[t.name as Action] || t.name }}</b>
        <p>{{ t.message }}</p>
      </div>
      <small class="mono">{{ time(t.at) }}</small>
    </div>
  </section>
</template>
