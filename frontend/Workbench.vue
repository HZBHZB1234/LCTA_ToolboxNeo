<script setup lang="ts">
import { computed, ref, watch } from "vue";
import {
  ArrowUpRight,
  BookOpen,
  Download,
  Check,
  FlaskConical,
  FolderOpen,
  Languages,
  RefreshCcw,
  FileJson,
  Search,
} from "lucide-vue-next";
import type { Project, Action, Status } from "./bridge";
const props = defineProps<{
  project?: Project;
  status: Status;
  busy: boolean;
}>();
const emit = defineEmits<{
  act: [a: Action, args?: Record<string, unknown>];
  settings: [];
}>();
const query = ref(""),
  pending = ref(false),
  idx = ref(0),
  draft = ref(""),
  page = ref(0);
const selected = ref<string[]>([]),
  gapOpen = ref(false);
const gaps = computed(() =>
  props.status.gaps?.active === props.status.active
    ? props.status.gaps
    : undefined,
);
watch(
  () => props.project,
  () => {
    gapOpen.value = false;
    selected.value = [];
    if (idx.value >= rows.value.length) idx.value = 0;
  },
);
function scan() {
  gapOpen.value = true;
  selected.value = [];
  emit("act", "scan");
}
const rows = computed(() => props.project?.rows || []);
const row = computed(() => rows.value[idx.value]);
const preview = computed(() =>
  draft.value.split(/(\[[A-Za-z0-9_]+\])/g).map((text) => ({
    text,
    term: text.startsWith("[")
      ? props.project?.glossary?.[text.slice(1, -1)]
      : undefined,
  })),
);
const needs = (i: number) =>
  !rows.value[i].cn || rows.value[i].issues.length > 0;
const remaining = computed(() => rows.value.filter((_, i) => needs(i)).length);
const results = computed(() =>
  rows.value
    .map((_, i) => i)
    .filter(
      (i) =>
        (!pending.value || needs(i)) &&
        (!query.value ||
          [
            rows.value[i].label,
            rows.value[i].cn,
            rows.value[i].en,
            rows.value[i].jp,
            rows.value[i].kr,
          ]
            .join(" ")
            .toLowerCase()
            .includes(query.value.toLowerCase())),
    ),
);
watch(
  () => props.project?.file,
  () => {
    idx.value = 0;
    query.value = "";
    pending.value = false;
    page.value = 0;
  },
);
watch([query, pending], () => {
  page.value = 0;
  if (results.value.length) idx.value = results.value[0];
});
watch(row, (v) => (draft.value = v?.cn || ""), { immediate: true });
</script>
<template>
  <div class="bar">
    <div>
      <h1>翻译工作台</h1>
      <p>原文对齐、技能句型与逐条校验</p>
    </div>
    <button @click="emit('settings')">模型设置</button>
    <button @click="emit('act', 'open', { id: 'cache' })" v-if="status.cache">
      缓存原文
    </button>
    <button class="primary" @click="emit('act', 'open')">
      <FolderOpen />打开原文
    </button>
  </div>
  <slot />
  <div class="bar" v-if="status.previous">
    <button class="text" @click="emit('act', 'previous')">
      ↶ 切换至上一份草稿
    </button>
  </div>
  <section class="card bar batchScope">
    <div class="grow">
      <b>批量翻译</b>
      <p>
        {{ status.config.model || "先设置模型" }} · 并发
        {{ status.config.concurrency }} · 自动复用已校验的译文
      </p>
    </div>
    <button
      v-if="status.resumable"
      @click="emit('act', 'batch', { id: 'resume', online: true })"
    >
      继续任务
    </button>
    <button @click="emit('act', 'batch', { id: 'directory', online: true })">
      选择目录
    </button>
    <button
      :disabled="!status.valid"
      @click="emit('act', 'batch', { id: 'full', online: true })"
    >
      全量翻译
    </button>
  </section>
  <details v-if="status.usage?.calls" class="card usage">
    <summary>
      {{ status.config.model }} · {{ status.usage.calls }} 次模型响应 ·
      {{
        status.usage.cost === null
          ? status.usage.allowance != null
            ? "订阅额度用量 " + status.usage.allowance.toFixed(6)
            : "暂无费用估算"
          : "已计价部分约 " +
            status.usage.cost.toFixed(5) +
            " " +
            status.usage.currency
      }}
    </summary>
    <p>
      输入 {{ status.usage.input ?? "未上报" }} · 输出
      {{ status.usage.output ?? "未上报" }} Token · 缓存
      {{ status.usage.cached ?? "—" }} · 推理
      {{ status.usage.reasoning ?? "—" }} ·
      {{ status.usage.reported }} 次有用量，{{ status.usage.priced }} 次可计价
    </p>
    <p>
      按请求时填写的单价累计，仅包含模型返回的数据，用量缺失和未定价部分不计入。
    </p>
  </details>
  <section class="card gapPanel">
    <div class="bar">
      <div class="grow">
        <b>增量补译</b>
        <p>
          {{
            gaps
              ? gaps.files.length +
                " 份文件 · " +
                gaps.count +
                " 处待处理（含 " +
                gaps.changed +
                " 处原文变更） · " +
                gaps.skipped +
                " 份异常"
              : "按 ID 比较当前汉化，首次扫描会建立原文快照"
          }}
        </p>
      </div>
      <button v-if="gaps?.files.length" @click="gapOpen = !gapOpen">
        {{ gapOpen ? "收起" : "选择文件" }}
      </button>
      <button @click="scan" :disabled="!status.active || busy">
        <Search />扫描缺失
      </button>
    </div>
    <template v-if="gaps && gapOpen && gaps.files.length">
      <div class="gapList">
        <label v-for="g of gaps.files" :key="g.name"
          ><input v-model="selected" type="checkbox" :value="g.name" /><span
            class="grow trim"
            >{{ g.name }}</span
          ><small>{{ g.count }} 条</small></label
        >
      </div>
      <div class="bar">
        <p class="grow">
          {{ selected.length }} / {{ gaps.files.length }} 份已选
        </p>
        <button
          @click="
            selected =
              selected.length === gaps.files.length
                ? []
                : gaps.files.map((g) => g.name)
          "
        >
          {{ selected.length === gaps.files.length ? "取消全选" : "全选" }}
        </button>
        <button
          :disabled="selected.length !== 1"
          @click="emit('act', 'batch', { files: selected })"
        >
          打开缺失条目</button
        ><button
          class="primary"
          :disabled="!selected.length"
          @click="emit('act', 'batch', { files: selected, online: true })"
        >
          批量翻译并导出
        </button>
      </div>
    </template>
  </section>
  <div v-if="!project" class="empty card">
    <Languages :size="36" />
    <h2>从一份游戏原文开始</h2>
    <p>
      选择 KR、EN 或 JP 目录下的 JSON 文件。<br />Neo
      会自动查找其他语种和本地已安装的术语。
    </p>
    <div class="bar">
      <button @click="emit('act', 'demo')"><FlaskConical />试用技能示例</button
      ><button v-if="status.project" @click="emit('act', 'project')">
        <BookOpen />继续上次工作
      </button>
    </div>
  </div>
  <template v-else>
    <section class="card">
      <div class="bar">
        <FileJson />
        <div class="grow trim">
          <b>{{ project.file }}</b>
          <p>
            {{ rows.length }} 条原文　{{ project.terms }} 个术语　{{
              remaining
            }}
            条待处理
          </p>
        </div>
        <button @click="emit('act', 'rules')">离线处理</button
        ><button class="primary" @click="emit('act', 'translate')">
          <Languages />模型翻译
        </button>
        <button
          :disabled="!!remaining || project.sample"
          @click="emit('act', 'export')"
        >
          <Download />导出
        </button>
      </div>
      <progress :value="rows.length - remaining" :max="rows.length || 1" />
    </section>
    <div class="editor card" v-if="row">
      <div class="rail">
        <div class="filter">
          <Search /><input v-model="query" placeholder="搜索文本或 ID" />
        </div>
        <label class="small"
          ><input type="checkbox" v-model="pending" />仅看待处理</label
        >
        <button
          v-for="i in results.slice(page * 30, page * 30 + 30)"
          :key="i"
          :class="{ selected: i === idx }"
          @click="idx = i"
        >
          <span class="trim"
            >{{ needs(i) ? "◌" : "✓" }}　{{
              rows[i].cn || rows[i].kr || rows[i].en || rows[i].jp
            }}</span
          >
        </button>
        <p v-if="!results.length">没有匹配的文本</p>
        <div v-if="results.length > 30" class="pager">
          <button :disabled="page === 0" @click="page--">上页</button
          >{{ page + 1 }} / {{ Math.ceil(results.length / 30)
          }}<button
            :disabled="(page + 1) * 30 >= results.length"
            @click="page++"
          >
            下页
          </button>
        </div>
      </div>
      <section class="detail">
        <p class="mono wrap">{{ row.kind }}　{{ row.label }}</p>
        <div
          v-for="(s, k) of { KR: row.kr, JP: row.jp, EN: row.en }"
          :key="k"
          v-show="s"
          class="language"
        >
          <small>{{ k }}</small
          ><span>{{ s }}</span>
        </div>
        <p v-if="row.hints" class="wrap">
          <span v-for="(target, term) in row.hints" :key="term"
            >{{ term }} → {{ target }}　</span
          >
        </p>
        <div v-if="draft && row.kind === '技能'" class="preview">
          <small>效果预览</small>
          <div>
            <template v-for="(token, n) of preview" :key="n"
              ><u v-if="token.term" :title="token.text">{{ token.term }}</u
              ><template v-else>{{ token.text }}</template></template
            >
          </div>
        </div>
        <div class="bar">
          <b>中文译稿</b><small>{{ row.method }}</small>
        </div>
        <textarea
          v-model="draft"
          rows="5"
          spellcheck="false"
          placeholder="输入译文，保留引擎标签和关键词空格"
        />
        <p class="issue" v-if="row.issues.length">
          △ {{ row.issues.join(" · ") }}
        </p>
        <p v-else-if="row.cn">✓ 已通过结构检查</p>
        <div class="bar">
          <button @click="emit('act', 'translate', { index: idx })">
            <RefreshCcw />重译本条
          </button>
          <button
            class="primary"
            :disabled="!draft"
            @click="emit('act', 'review', { index: idx, text: draft })"
          >
            <Check />保存并检查
          </button>
        </div>
      </section>
    </div>
    <div class="bar">
      <p class="grow">
        {{
          project.sample
            ? "示例仅供预览。打开真实原文后可导出。"
            : project.file.startsWith("noticeDetail_")
              ? "本地公告输出在 translations/notices。"
              : "导出会保留原文件结构，输出在 translations/output。"
        }}
      </p>
      <button
        class="text"
        @click="
          emit('act', 'folder', {
            id: project.file.startsWith('noticeDetail_') ? 'notices' : 'output',
          })
        "
      >
        输出目录<ArrowUpRight />
      </button>
    </div>
  </template>
</template>
