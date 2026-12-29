import { computed, ref, shallowRef, toRaw, watch } from "vue";
import { includesRow, needs, type Studio } from "./session";

export function useQueue(studio: Studio) {
  const { state, drafts, project } = studio;
  const results = shallowRef<number[]>();
  const searching = ref(false);
  const length = computed(
    () => results.value?.length ?? studio.rows.value.length,
  );
  const indexAt = (pos: number) => (results.value ? results.value[pos] : pos);
  const position = computed(() =>
    results.value ? results.value.indexOf(state.index) : state.index,
  );
  const active = computed(() =>
    position.value >= 0 && length.value > 0
      ? studio.rows.value[state.index]
      : undefined,
  );
  function select(pos: number) {
    if (pos >= 0 && pos < length.value) state.index = indexAt(pos);
  }
  function move(step: number) {
    select(Math.min(length.value - 1, Math.max(0, position.value + step)));
  }
  function clear() {
    state.filter = "all";
    state.scope = "";
    state.query = "";
  }
  function nextPending() {
    const rows = toRaw(studio.rows.value);
    for (let step = 1; step <= rows.length; step++) {
      const i = (state.index + step) % rows.length;
      if (needs(rows[i]) || drafts.has(i)) {
        if (results.value && !results.value.includes(i)) clear();
        state.index = i;
        return;
      }
    }
  }

  // A plain list is implicit. Filter a stable snapshot in bounded slices. An
  // interrupted search never replaces a later query or steals the selection.
  watch(
    [
      project,
      () => state.query,
      () => state.filter,
      () => state.scope,
      () => state.revision,
      () =>
        state.filter === "dirty" || state.filter === "pending"
          ? drafts.size
          : 0,
    ],
    ([p, input, filter, scope], previous, onCleanup) => {
      const query = input.toLowerCase().trim();
      searching.value = false;
      if (!p || (!query && !scope && filter === "all")) {
        results.value = undefined;
        return;
      }
      const found: number[] = [];
      const rows = toRaw(p.rows);
      const isNew = p !== previous?.[0];
      if (isNew) results.value = [];
      let cursor = 0,
        timer = 0,
        cancelled = false;
      onCleanup(() => {
        cancelled = true;
        window.clearTimeout(timer);
      });
      function slice() {
        if (cancelled) return;
        const deadline = performance.now() + 5;
        while (cursor < rows.length) {
          const i = cursor++;
          const row = rows[i];
          const dirty = drafts.has(i);
          const match =
            filter === "all" ||
            (filter === "pending" && (needs(row) || dirty)) ||
            (filter === "issue" && !!row.issues.length) ||
            (filter === "dirty" && dirty);
          if (
            match &&
            (!scope || includesRow(row, scope)) &&
            (!query ||
              studio.matches(i, query) ||
              drafts.get(i)?.toLowerCase().includes(query))
          )
            found.push(i);
          if (cursor % 128 === 0 && performance.now() > deadline) break;
        }
        if (cursor < rows.length) {
          searching.value = true;
          timer = window.setTimeout(slice, 0);
          return;
        }
        searching.value = false;
        results.value = found;
        if (found.length && !found.includes(state.index))
          state.index = found.find((i) => i >= state.index) ?? found[0];
      }
      slice();
    },
    { immediate: true },
  );
  return {
    results,
    searching,
    length,
    indexAt,
    position,
    active,
    select,
    move,
    clear,
    nextPending,
  };
}

export function location(label: string) {
  if (!label) return "";
  return label
    .replace(/^\/dataList\//, "")
    .replaceAll("/=", "/")
    .replace(/^=/, "")
    .replaceAll("levelList/", "Lv.")
    .replaceAll("coinlist/", "Coin ")
    .replaceAll("coindescs/", "");
}
