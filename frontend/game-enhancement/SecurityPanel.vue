<script setup lang="ts">
import { computed } from "vue";
import FeatureRow from "./FeatureRow.vue";
import type { FeatureId, Mode, Options, Page } from "./bridge";
import { enabled, modeLabels, safetyHint, type RowInfo } from "./options";

const props = defineProps<{ page: Page; row: (id: FeatureId) => RowInfo }>();
defineEmits<{ clear: [] }>();
const draft = defineModel<Options>({ required: true });
const readback = computed(() => props.page.session.feedback.security);
const coverageLabels = {
  covered: "已覆盖",
  partial: "部分覆盖",
  uncovered: "未覆盖",
  na: "不适用",
};
const enabledIds = computed(
  () =>
    new Set(
      props.page.mods
        .filter((item) => enabled(item, draft.value))
        .map((item) => item.id),
    ),
);
const otherReceipts = computed(() =>
  Object.entries(props.page.session.feedback.receipts).filter(
    ([id]) =>
      id.startsWith("X02-") &&
      !props.page.security.domains.some((item) => item.id === id),
  ),
);
function changeMode(event: Event) {
  const mode = (event.target as HTMLSelectElement).value as Mode["mode"];
  const saved = props.page.saved.security.X01;
  draft.value.security.X01 =
    mode === "manual"
      ? saved.mode === "manual"
        ? structuredClone(saved)
        : { mode, counts: [0, 0, 0, 0], window_ms: 0, jitter_ms: 0 }
      : { mode };
}
</script>
<template>
  <section id="ge-security" aria-labelledby="ge-security-title">
    <h2 id="ge-security-title">
      安全 <button @click="$emit('clear')">清除安全设置</button>
    </h2>
    <p>本页不记录账号、凭据、原始按键或请求正文。安全设置无法保证消除风险。</p>
    <FeatureRow id="X01" title="计数模式" :hint="safetyHint" :info="row('X01')">
      <select
        aria-label="计数模式"
        :value="draft.security.X01.mode"
        @change="changeMode"
      >
        <option v-for="(name, key) of modeLabels" :key="key" :value="key">
          {{ name }}
        </option>
      </select>
      <template v-if="draft.security.X01.mode === 'manual'">
        <label v-for="(_, index) of draft.security.X01.counts" :key="index">
          计数 {{ index + 1 }}
          <input
            type="number"
            min="0"
            max="4294967295"
            v-model.number="draft.security.X01.counts[index]"
          />
        </label>
        <label
          >窗口（毫秒）<input
            type="number"
            min="0"
            max="4294967295"
            v-model.number="draft.security.X01.window_ms"
        /></label>
        <label
          >抖动（毫秒）<input
            type="number"
            min="0"
            max="4294967295"
            v-model.number="draft.security.X01.jitter_ms"
        /></label>
      </template>
    </FeatureRow>
    <p>
      会话回读 · 计数 {{ readback.counts?.join(" / ") ?? "—" }} · 窗口
      {{ readback.window_ms ?? "—" }} ms · 抖动
      {{ readback.jitter_ms ?? "—" }} ms
    </p>
    <details open>
      <summary>安全域 <small>X02</small></summary>
      <FeatureRow
        v-for="item of page.security.domains"
        :key="item.id"
        :id="item.id"
        :title="item.title"
        :hint="item.description"
        :info="row(item.id)"
      >
        <input
          class="switch"
          type="checkbox"
          role="switch"
          :aria-label="item.title"
          v-model="draft.security[item.id]"
        />
      </FeatureRow>
      <p v-if="!page.security.domains.length">暂无安全域数据。</p>
      <FeatureRow
        v-for="[id] of otherReceipts"
        :key="id"
        :id="id as FeatureId"
        title="安全域回执"
        hint="未提供安全域描述"
        :info="row(id as FeatureId)"
      />
    </details>
    <details open>
      <summary>覆盖矩阵</summary>
      <p v-if="!page.security.rows.length">暂无覆盖矩阵数据。</p>
      <div v-else class="ge-table">
        <table>
          <thead>
            <tr>
              <th>修改项</th>
              <th>字段</th>
              <th>净化项</th>
              <th>状态</th>
              <th>证据</th>
            </tr>
          </thead>
          <tbody>
            <tr
              v-for="(r, i) of page.security.rows"
              :key="i"
              :class="{ 'ge-enabled': enabledIds.has(r.mod_id) }"
            >
              <th>
                {{ r.mod_title }} <small>{{ r.mod_id }}</small
                ><b v-if="enabledIds.has(r.mod_id)">草稿已启用</b>
              </th>
              <td>{{ r.fields.join("、") }}</td>
              <td>{{ r.sanitize }}</td>
              <td>{{ coverageLabels[r.status] }}</td>
              <td>{{ r.evidence }}</td>
            </tr>
          </tbody>
        </table>
      </div>
    </details>
  </section>
</template>
