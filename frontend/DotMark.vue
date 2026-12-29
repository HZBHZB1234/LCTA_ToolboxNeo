<script setup lang="ts">
import { onMounted, onBeforeUnmount, ref, watch } from "vue";
import { reduced } from "./motion";

const props = defineProps<{ dark: boolean }>();
const canvas = ref<HTMLCanvasElement>();
const fallback = ref(false);
const preference = matchMedia("(prefers-reduced-motion: reduce)");
let resize: ResizeObserver | undefined,
  visibility: IntersectionObserver | undefined;
let frame = 0,
  visible = true;
let context: CanvasRenderingContext2D | null = null;
let x = -1,
  strength = 0,
  pulse = -1000,
  last = 0,
  center = 0;
let field: { x: number; y: number; depth: number; ink: boolean }[] = [];
let unit = 0,
  width = 0,
  height = 0;
let ink = "",
  faint = "";
function glyph(x: number, y: number) {
  // Hand-set, 43 by 13 geometric wordmark. All three letters share a 3-cell stroke.
  if (x < 0 || y < 0 || x >= 43 || y >= 13) return false;
  if (x < 13) return x < 3 || x >= 10 || (x - y >= -1 && x - y <= 2);
  if (x >= 15 && x < 27)
    return x < 18 || y <= 2 || y >= 10 || (y >= 5 && y <= 7 && x < 25);
  if (x < 29) return false;
  const dx = Math.abs(x - 35.5),
    dy = Math.abs(y - 6);
  return dx + dy <= 10.5 && (dx >= 4 || dy >= 4 || dx + dy >= 6.5);
}
function layout() {
  const el = canvas.value;
  if (!el || !context || !el.clientWidth || !el.clientHeight) return;
  width = el.clientWidth;
  height = el.clientHeight;
  const scale = Math.min(2, window.devicePixelRatio || 1);
  el.width = Math.round(width * scale);
  el.height = Math.round(height * scale);
  context.setTransform(scale, 0, 0, scale, 0, 0);
  unit = Math.min(width / 55, height / 23) / 2;
  const cols = Math.ceil(width / unit / 2) + 1,
    rows = Math.ceil(height / unit / 2) + 1;
  field = [];
  for (let i = -cols; i <= cols; i++) {
    for (let j = -rows; j <= rows; j++) {
      const hit = glyph(Math.floor((i + 43) / 2), Math.floor((j + 13) / 2));
      const depth =
        (Math.sin(i * 0.119 + j * 0.16) + Math.cos(j * 0.3 - i * 0.08) + 2) *
        0.25;
      field.push({
        x: width * 0.5 + (i + 0.5) * unit,
        y: height * 0.5 + (j + 0.5) * unit,
        depth,
        ink: hit,
      });
    }
  }
  colors();
}
function colors() {
  if (!canvas.value) return;
  const style = getComputedStyle(canvas.value);
  ink = style.color;
  faint = style.getPropertyValue("--dot").trim();
  paint(performance.now());
}
function animate() {
  if (frame || !visible || document.hidden || reduced()) return;
  frame = requestAnimationFrame((t) => {
    frame = 0;
    if (!visible || document.hidden || reduced()) return;
    const target = x < 0 ? 0 : 1;
    strength +=
      (target - strength) * (1 - Math.exp(-Math.min(30, t - last) / 60));
    last = t;
    if (Math.abs(target - strength) < 0.008) strength = target;
    paint(t);
    if (strength !== target || t - pulse < 780) animate();
  });
}
let mouseX = 0,
  mouseY = 0;
function paint(t: number) {
  const c = context;
  if (!c || !unit) return;
  c.clearRect(0, 0, width, height);
  const wave = (t - pulse) / 760;
  const active = wave < 1 && !reduced();
  const radius = unit * 20;
  const extra = strength > 0 && !reduced();
  let current = "";
  for (const dot of field) {
    let glow = 0;
    if (extra) {
      const dx = mouseX - dot.x,
        dy = mouseY - dot.y;
      glow =
        strength *
        Math.max(0, 1 - (dx * dx + dy * dy) / (radius * radius)) ** 2;
    }
    if (active)
      glow +=
        Math.max(
          0,
          1 - Math.abs(Math.abs(dot.x - center) / width - wave * 1.12) / 0.1,
        ) *
        (1 - wave);
    const tone = dot.ink || glow > 0.1 ? ink : faint;
    if (tone !== current) {
      current = tone;
      c.fillStyle = tone;
    }
    const edge = Math.min(
      1,
      (width / 2 - Math.abs(dot.x - width / 2)) / 42,
      (height / 2 - Math.abs(dot.y - height / 2)) / 30,
    );
    if (edge <= 0) continue;
    c.globalAlpha = dot.ink
      ? Math.min(1, 0.66 + 0.34 * dot.depth + glow * 0.6)
      : Math.min(0.9, (0.32 + 0.28 * dot.depth + glow * 0.6) * edge);
    const size =
      unit *
      (dot.ink ? 0.76 + 0.13 * dot.depth + 0.1 * glow : 0.31 + 0.55 * glow);
    c.fillRect(dot.x - size * 0.5, dot.y - size * 0.5, size, size);
  }
  c.globalAlpha = 1;
}
function move(e: PointerEvent) {
  if (reduced() || e.pointerType === "touch") return;
  x = mouseX = e.offsetX;
  mouseY = e.offsetY;
  animate();
}
function out() {
  x = -1;
  animate();
}
function scan(e: MouseEvent) {
  if (reduced()) return;
  center = e.detail ? e.offsetX : width / 2;
  pulse = performance.now();
  animate();
}
function pause() {
  if (frame) cancelAnimationFrame(frame);
  frame = 0;
  x = -1;
  strength = 0;
  pulse = -1000;
  if (visible && !document.hidden) paint(performance.now());
}
watch(() => props.dark, colors, { flush: "post" });
onMounted(() => {
  const el = canvas.value!;
  context = el.getContext("2d");
  if (!context) {
    fallback.value = true;
    return;
  }
  resize = new ResizeObserver(layout);
  resize.observe(el);
  visibility = new IntersectionObserver(([entry]) => {
    visible = entry.isIntersecting;
    pause();
  });
  visibility.observe(el);
  preference.addEventListener("change", pause);
  document.addEventListener("visibilitychange", pause);
  layout();
});
onBeforeUnmount(() => {
  resize?.disconnect();
  visibility?.disconnect();
  document.removeEventListener("visibilitychange", pause);
  preference.removeEventListener("change", pause);
  if (frame) cancelAnimationFrame(frame);
});
</script>
<template>
  <div class="dot-mark">
    <button
      v-if="!fallback"
      aria-label="点亮 NEO 点阵"
      @pointermove="move"
      @pointerleave="out"
      @click="scan"
    >
      <canvas ref="canvas" aria-hidden="true" />
    </button>
    <span v-else>NEO</span>
  </div>
</template>
