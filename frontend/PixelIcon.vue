<script setup lang="ts">
defineProps<{ name: "folder" | "download" | "language" | "type" }>();
</script>
<template>
  <svg
    class="pixel-icon"
    viewBox="0 0 28 26"
    fill="currentColor"
    shape-rendering="crispEdges"
    aria-hidden="true"
  >
    <g v-if="name === 'folder'">
      <path d="M1 4h2V2h8v2h2v2h11v2h1v14H1Z" opacity=".35" />
      <path d="M1 4h10v2h2v2H3v12h19V8h2v14H1Z" />
      <path d="M13 6h10v2H13z" />
      <path d="M4 11h23v3h-1v3h-1v3h-1v2H1v-3h1v-4h2Z" />
      <path d="M13 13h3v2h2v2h-3v2h-3v-2h-2v-2h3Z" fill="var(--card)" />
    </g>
    <g v-else-if="name === 'language'">
      <path opacity=".22" d="M0 3h18v15H6l-4 4v-4H0Z" />
      <path
        d="M1 3h17v2H3v12h2v2H1ZM7 6h2v2h4v2h-2v2H9v2H7v2H5v-2h2v-2H5v-2H4V8h3Z"
        fill-rule="evenodd"
      />
      <path fill="var(--card)" d="M7 10h2v2H7z" />
      <path d="M14 9h13v13h-2v3h-2v-2h-2v-1h-9V11h2Z" />
      <path
        d="M18 12h3v2h2v6h-2v-2h-3v2h-2v-6h2Zm0 2v2h3v-2Z"
        fill-rule="evenodd"
        fill="var(--card)"
      />
    </g>
    <g v-else-if="name === 'download'">
      <path d="M10 3h8v2h3v3h4v2h2v8h-3v2H4v-2H1v-7h2V9h4V5h3Z" opacity=".28" />
      <path
        d="M9 3h10v2H9zM7 5h2v5H4v2H2v4h2v2h4v2H3v-2H0v-7h2V9h2V8h3ZM19 5h2v3h4v2h2v8h-2v2h-5v-2h4v-2h1v-4h-1v-2h-5Z"
      />
      <path d="M12 11h4v7h4v2h-2v2h-2v2h-4v-2h-2v-2H8v-2h4Z" />
    </g>
    <g v-else>
      <path opacity=".26" d="M1 6h20v17H1Z" />
      <path d="M3 8h14v4h-2v-2h-3v9h3v2H5v-2h3v-9H5v2H3Z" />
      <path
        d="M21 1h2v3h2v2h3v2h-3v2h-2v3h-2v-3h-2V8h-3V6h3V4h2ZM21 15h2v2h2v2h-2v2h-2v-2h-2v-2h2Z"
      />
    </g>
  </svg>
</template>
