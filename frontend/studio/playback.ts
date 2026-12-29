import { computed, onBeforeUnmount, shallowRef } from "vue";
import type { NetworkJob } from "./session";
import type { Delivery, LiveLane, Profile } from "../bridge";

// Sampled locally from three loopback endpoints (3+4+5 concurrent requests).
// Each row contains elapsed time, route ID, batch size, latency and the first
// returned phrase. This isolated playback neither calls the bridge nor mutates
// the current project, provider configuration, accounting or translation memory.
const recording: [number, string, number, number, string][] = [
  [1200, "B", 33, 1035, "等待回应。"],
  [1309, "B", 33, 1070, "阅读下一页。"],
  [1416, "B", 33, 1217, "核对文本。"],
  [1416, "A", 33, 1249, "发送报告。"],
  [1523, "C", 33, 1396, "门开着。"],
  [1633, "C", 33, 1432, "等待回应。"],
  [1740, "C", 33, 1578, "阅读下一页。"],
  [1740, "A", 33, 1612, "门开着。"],
  [1963, "C", 33, 1761, "打开灯光。"],
  [1963, "B", 33, 1792, "发送报告。"],
  [2078, "A", 33, 1942, "记录信号。"],
  [2184, "C", 33, 1975, "核对文本。"],
  [2184, "B", 33, 996, "打开灯光。"],
  [2403, "B", 33, 1176, "记录信号。"],
  [2717, "C", 33, 960, "核对文本。"],
  [2717, "B", 33, 1356, "发送报告。"],
  [2934, "A", 33, 1141, "打开灯光。"],
  [2934, "A", 33, 1536, "阅读下一页。"],
  [3147, "B", 33, 926, "门开着。"],
  [3253, "C", 33, 1323, "记录信号。"],
  [3253, "C", 33, 1717, "等待回应。"],
  [3470, "B", 33, 1503, "发送报告。"],
  [3470, "C", 33, 1898, "门开着。"],
  [3470, "B", 33, 1108, "核对文本。"],
  [3790, "A", 33, 1684, "阅读下一页。"],
  [4005, "C", 33, 1288, "打开灯光。"],
  [4005, "C", 33, 1866, "等待回应。"],
  [4005, "B", 33, 894, "等待回应。"],
  [4220, "B", 33, 1468, "记录信号。"],
  [4328, "C", 33, 1072, "门开着。"],
  [4544, "C", 33, 1254, "核对文本。"],
  [4544, "A", 33, 1651, "发送报告。"],
  [4768, "A", 33, 1831, "阅读下一页。"],
  [4874, "B", 33, 1435, "打开灯光。"],
  [4981, "C", 33, 1038, "等待回应。"],
  [5093, "C", 33, 1615, "记录信号。"],
  [5205, "C", 33, 1219, "门开着。"],
  [5311, "B", 33, 1797, "发送报告。"],
  [5311, "B", 33, 1400, "核对文本。"],
  [5638, "A", 33, 1004, "阅读下一页。"],
  [5747, "A", 33, 1978, "阅读下一页。"],
  [5747, "B", 33, 1582, "打开灯光。"],
  [5961, "A", 33, 1186, "等待回应。"],
  [6067, "C", 33, 1762, "记录信号。"],
  [6280, "B", 33, 1367, "门开着。"],
  [6280, "B", 33, 972, "发送报告。"],
  [6494, "C", 33, 1946, "发送报告。"],
  [6601, "B", 33, 1151, "阅读下一页。"],
  [6601, "C", 33, 1549, "核对文本。"],
  [6815, "C", 33, 1728, "打开灯光。"],
  [6921, "A", 33, 1332, "等待回应。"],
  [7134, "C", 33, 1910, "记录信号。"],
  [7243, "A", 33, 1515, "门开着。"],
  [7470, "B", 33, 1694, "核对文本。"],
  [7824, "A", 18, 1876, "打开灯光。"],
];
export type RouteProfile = Pick<
  Profile,
  "id" | "name" | "model" | "kind" | "concurrency"
>;
export const recordedRoutes: RouteProfile[] = ["A", "B", "C"].map((id, i) => ({
  id: "example-" + id,
  name: "模拟线路 " + id,
  kind: "custom",
  model: "loopback-" + id,
  concurrency: i + 3,
}));
export const recordedTotal = recording.reduce((n, r) => n + r[2], 0);
const duration = recording.at(-1)![0];
const all: Delivery[] = recording.map(([, id, count, ms, text], i) => ({
  seq: i + 1,
  id: "example-" + id,
  phase: "翻译",
  count,
  ms,
  text,
}));
export function usePlayback() {
  const example = shallowRef<NetworkJob>();
  let start = 0,
    timer = 0;
  function stop() {
    clearTimeout(timer);
    example.value = undefined;
  }
  function update() {
    const elapsed = Date.now() - start;
    const count = recording.findIndex((row) => row[0] > elapsed);
    const complete = count < 0;
    const completed = complete ? all : all.slice(0, count);
    // Reconstruct in-flight totals from the measured ceilings and remaining
    // batches. A live job always uses native counters instead.
    const lanes: LiveLane[] = recordedRoutes.map((p) => {
      const responses = completed.filter((e) => e.id === p.id);
      const remaining =
        all.filter((e) => e.id === p.id).length - responses.length;
      const active = Math.min(remaining, p.concurrency);
      return {
        ...p,
        active,
        limit: p.concurrency,
        peak: p.concurrency,
        requests: active + responses.length,
        replies: responses.length,
        rows: responses.reduce((sum, e) => sum + e.count, 0),
        tokens: 0,
        ms: responses.at(-1)?.ms ?? 0,
        disabled: false,
        waiting: false,
        errors: 0,
      };
    });
    const rows = lanes.reduce((n, l) => n + l.rows, 0);
    const active = lanes.reduce((n, l) => n + l.active, 0);
    example.value = {
      started: start,
      ended: complete ? start + duration : undefined,
      running: !complete,
      stage: complete
        ? "回放完成 · " + recordedTotal + " 条"
        : "本地模拟 · 等待回传",
      percent: Math.floor((rows * 100) / recordedTotal),
      action: "translate",
      account: "离线演示",
      stats: {
        completed: rows,
        total: recordedTotal,
        active,
        limit: 12,
        speed: (rows * 1000) / Math.max(elapsed, 1),
        eta: null,
      },
      traffic: {
        network: { parallel: true, lanes, tape: completed.slice(-32) },
        requests: completed.length + active,
        replies: completed.length,
        memory: 0,
        rules: 0,
        terms: 0,
        reviews: 0,
        tokens: 0,
        switches: 0,
      },
    };
    if (!complete)
      timer = window.setTimeout(
        update,
        Math.max(10, recording[count][0] - elapsed),
      );
  }
  function play() {
    clearTimeout(timer);
    start = Date.now();
    update();
  }
  onBeforeUnmount(stop);
  return { example, play, stop, replaying: computed(() => !!example.value) };
}
