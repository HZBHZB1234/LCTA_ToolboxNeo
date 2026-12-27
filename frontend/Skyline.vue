<script setup lang="ts">
// Deterministic illustration. The city stays identical across navigation and builds.
let seed = 83;
const next = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
const layers = [0, 1, 2].map((layer) =>
  Array.from({ length: 31 }, (_, i) => {
    const height =
      17 + Math.round(next() * 71) + 30 * Math.sin(i / 7) - layer * 17;
    return {
      x: i * 19 + layer * 4,
      h: height,
      w: 12 + next() * 20,
      antenna: next() > 0.72,
    };
  }),
);
</script>
<template>
  <svg
    viewBox="0 0 600 270"
    preserveAspectRatio="xMaxYMax slice"
    aria-hidden="true"
    class="sky"
  >
    <defs>
      <pattern id="lights" width="7" height="9" patternUnits="userSpaceOnUse">
        <path
          d="M2 1v3"
          stroke="#bfbfbf"
          stroke-opacity=".32"
          stroke-width="2"
        />
      </pattern>
      <linearGradient id="sun" x2="0" y2="1">
        <stop stop-color="#f0f0ef" />
        <stop offset="1" stop-color="#68686c" />
      </linearGradient>
      <pattern id="track" width="12" height="5" patternUnits="userSpaceOnUse">
        <path d="M0 0L12 5" stroke="#888" />
      </pattern>
    </defs>
    <circle cx="400" cy="130" r="98" fill="url(#sun)" />
    <circle
      cx="400"
      cy="130"
      r="109"
      fill="none"
      stroke="#ffffff44"
      stroke-dasharray="1 5"
    />
    <path
      d="M0 193L110 118 170 127 295 88 318 101 370 105 440 149 526 83 560 88 600 74V270H0Z"
      fill="#505055"
    />
    <g
      v-for="(buildings, i) in layers"
      :key="i"
      :fill="['#3c3c3f', '#27272b', '#19191c'][i]"
    >
      <g
        v-for="b in buildings"
        :key="b.x"
        :transform="'translate(' + b.x + ' ' + (210 - b.h) + ')'"
      >
        <rect :width="b.w" :height="130" />
        <rect x="3" y="-5" :width="b.w / 2" height="8" />
        <path v-if="b.antenna" d="M8 -26V0" stroke="currentColor" />
        <rect
          x="2"
          y="6"
          :width="b.w - 5"
          height="77"
          fill="url(#lights)"
          :opacity="0.75 - i * 0.2"
        />
      </g>
    </g>
    <g stroke="#09090b" fill="none">
      <path
        d="M0 77Q231 188 465 69Q548 90 635 59M0 89Q234 198 465 84Q546 101 635 77"
        stroke-width="1.7"
      />
      <path d="M465 59V237M484 116V225" stroke-width="6" />
      <path d="M446 71H484M446 85H484M461 126H497" stroke-width="4" />
    </g>
    <path d="M0 232L600 196V212L0 248Z" fill="#08080a" />
    <path d="M0 231L600 195" stroke="#999" />
    <path
      d="M422 211L422 270M533 204V270M264 223V270"
      stroke="#09090b"
      stroke-width="16"
    />
    <g transform="translate(210 191) rotate(-3.5)">
      <path d="M0 23V3H128L147 9 155 20V25H0Z" fill="#09090b" stroke="#888" />
      <path
        d="M8 9H128"
        stroke="#bebec2"
        stroke-width="8"
        stroke-dasharray="9 3"
      />
      <path d="M135 9H143L151 17H135Z" fill="#ddd" />
      <circle
        v-for="x in [12, 35, 126, 146]"
        :key="x"
        :cx="x"
        cy="24"
        r="5"
        fill="#000"
      />
    </g>
  </svg>
</template>
