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
import { current, type Project, type Action, type Status } from "./bridge";
const props = defineProps<{
  project?: Project;
  status: Status;
  busy: boolean;
}>();
const emit = defineEmits<{
  act: [a: Action, args?: Record<string, unknown>];
  settings: [];
  packages: [];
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
const review = ref(false),
  advanced = ref(false);
watch(
  () => props.project,
  (p) => {
    review.value = !!p && !p.batchResult;
    gapOpen.value = false;
  },
  { immediate: true },
);
watch(
  () => gaps.value?.files.map((f) => f.name).join("|"),
  () => {
    selected.value = gaps.value?.files.map((f) => f.name) || [];
  },
  { immediate: true },
);
function scan() {
  review.value = false;
  gapOpen.value = false;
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
const remaining = computed(() =>
  rows.value.filter((r) => !r.cn?.trim() || r.severity === "error").length,
);
const warnings = computed(() =>
  rows.value.filter((r) => r.severity === "warning").length,
);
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
  <div class="flow-page work-start">
    <div class="flow-row">
      <h1 class="grow">翻译工作台</h1>
      <button @click="emit('settings')">模型设置</button>
    </div>
    <section class="card flow-block">
      <div class="flow-row">
        <h2 class="grow"><Languages />增量补译</h2>
        <span class="pill">本机扫描</span>
      </div>
      <div class="flow-row split">
        <small>当前汉化</small><b class="grow wrap">{{ current(status) }}</b
        ><button class="text" @click="emit('packages')">
          {{ status.active ? "切换" : "选择汉化包" }}
        </button>
      </div>
      <div class="flow-row split">
        <small>游戏原文</small><b>{{ status.valid ? "韩文" : "未找到游戏" }}</b>
        <p>日文、英文辅助对照</p>
      </div>
      <div class="wizard">
        <template v-if="!status.valid || !status.active"
          ><b>{{ status.valid ? "请先启用汉化包" : "请先配置游戏目录" }}</b>
          <p>选择汉化后，工作台会对照游戏原文查找遗漏。</p></template
        >
        <template v-else-if="gaps"
          ><b>{{
            gaps.count
              ? "发现 " + gaps.count + " 处待补译"
              : gaps.skipped
                ? "扫描结束，部分文件异常"
                : "未发现待补译内容"
          }}</b>
          <p>
            缺失 {{ gaps.count - gaps.changed }} · 原文变更 {{ gaps.changed }} ·
            跳过 {{ gaps.skipped }} 份异常文件
          </p></template
        >
        <template v-else
          ><b>检查缺失和原文更新</b>
          <p>
            首次扫描建立快照。保留已有译文，只补齐缺失或原文已变化的条目。
          </p></template
        >
        <div class="flow-row actions">
          <button
            v-if="!status.active || !status.valid"
            class="primary"
            @click="emit('packages')"
          >
            前往汉化管理
          </button>
          <template v-else>
            <button
              v-if="gaps?.count"
              class="primary"
              :disabled="busy || !selected.length"
              @click="emit('act', 'batch', { files: selected, online: true })"
            >
              补译并生成汉化包
            </button>
            <button
              :class="{ primary: !gaps?.count }"
              @click="scan"
              :disabled="busy"
            >
              <Search />{{ gaps ? "重新扫描" : "扫描差异" }}
            </button>
            <button
              v-if="gaps?.count"
              :disabled="busy"
              @click="gapOpen = !gapOpen"
            >
              {{ gapOpen ? "收起" : "选择范围" }} · {{ selected.length }} 份
            </button>
          </template>
          <button
            v-if="status.resumable"
            :disabled="busy"
            @click="emit('act', 'batch', { id: 'resume', online: true })"
          >
            继续任务
          </button>
        </div>
      </div>
      <template v-if="gapOpen && gaps?.files.length">
        <div class="gapList">
          <label v-for="g in gaps.files" :key="g.name"
            ><input v-model="selected" type="checkbox" :value="g.name" /><span
              class="grow trim"
              >{{ g.name }}</span
            ><small>{{ g.count }} 条</small></label
          >
        </div>
        <div class="flow-row">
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
            :disabled="busy || selected.length !== 1"
            @click="emit('act', 'batch', { files: selected })"
          >
            查看单份文件
          </button>
        </div></template
      >
    </section>
    <div v-if="project?.batchResult" class="flow-note">
      已通过 {{ project.batchResult.finished }} 份 ·
      {{ project.batchResult.issues }} 份需复核，{{ project.batchResult.warnings ?? 0 }} 条警告
    </div>
    <section class="card flow-row" v-if="status.generated || status.canApply">
      <div class="grow">
        <b>{{
          status.generated ? "完整汉化包已就绪" : "已导出校验通过的译文"
        }}</b>
        <p>原汉化仍在使用，启用后可以切回。</p>
      </div>
      <template v-if="status.generated"
        ><button
          class="text"
          @click="emit('act', 'folder', { id: 'generated' })"
        >
          查看结果</button
        ><button
          class="primary"
          :disabled="busy"
          @click="emit('act', 'install', { id: '@generated' })"
        >
          启用补译包
        </button></template
      >
      <button v-else :disabled="busy" @click="emit('act', 'generate')">
        合并并生成完整包
      </button>
    </section>
    <slot />
    <div class="flow-row">
      <button
        class="text"
        @click="advanced = !advanced"
        :aria-expanded="advanced"
      >
        {{ advanced ? "收起高级设置" : "高级设置 · 自定义翻译源" }}
      </button>
      <button v-if="project" @click="review = !review">
        {{ review ? "收起校对" : "查看与校对" }}
      </button>
      <button v-else-if="status.project" @click="emit('act', 'project')">
        继续上次工作
      </button>
    </div>
    <section v-if="advanced" class="card flow-block">
      <h2>自定义翻译源</h2>
      <p>
        默认从游戏目录的 Localize 读取原文，全量翻译使用设置中的默认语种。也可以手动选择其他文件或目录。
      </p>
      <div class="flow-row">
        <button :disabled="busy" @click="emit('act', 'open')">
          <FolderOpen />打开原文
        </button>
        <button :disabled="busy" @click="emit('act', 'open', { id: 'notice' })">
          <BookOpen />本地公告翻译
        </button>
        <button :disabled="busy || !status.valid" @click="emit('act', 'preload')">
          同步游戏原文
        </button>
        <button
          @click="emit('act', 'batch', { id: 'directory', online: true })"
        >
          选择目录
        </button>
        <button
          :disabled="!status.valid"
          @click="emit('act', 'batch', { id: 'full', online: true })"
        >
          全量翻译
        </button>
        <button @click="emit('act', 'demo')">
          <FlaskConical />试用技能示例
        </button>
        <button v-if="status.previous" @click="emit('act', 'previous')">
          上一份草稿
        </button>
      </div>
      <p v-if="status.usage?.calls">
        {{ status.usage.calls }} 次模型响应 ·
        {{
          status.usage.cost == null
            ? "暂无费用估算"
            : status.usage.cost.toFixed(5) + " " + status.usage.currency
        }}
        · 输入 {{ status.usage.input ?? "未上报" }} / 输出
        {{ status.usage.output ?? "未上报" }} Token
      </p>
    </section>
  </div>
  <template v-if="project && review">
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
      <small v-if="warnings">{{ warnings }} 条警告，可导出后复核</small>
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
          {{ row.severity === "error" ? "错误" : row.severity === "info" ? "提示" : "警告" }} · {{ row.issues.join(" · ") }}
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
              ? "已选择公告输出目录。"
              : "结构错误会阻止导出。警告可在导出前复核。"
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
