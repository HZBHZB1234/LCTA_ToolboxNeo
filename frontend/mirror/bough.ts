// Seed of Mirror's GoldenBough canvas renderer.
const palette = [
  "#74400b",
  "#af5a09",
  "#ca7509",
  "#f39b08",
  "#ffc518",
  "#ffda32",
  "#ffe978",
  "#fff8ce",
];

function noise(x: number, y: number) {
  const value = Math.sin(127.1 * x + 311.7 * y) * 43758.5453;
  return value - Math.floor(value);
}

function sample(
  image: HTMLImageElement,
  width: number,
  height: number,
  step: number,
) {
  const buffer = document.createElement("canvas");
  const cols = (buffer.width = Math.ceil(width / step));
  const rows = (buffer.height = Math.ceil(height / step));
  const ctx = buffer.getContext("2d");
  if (!ctx) return [];
  const {
    offsetLeft: left,
    offsetTop: top,
    offsetWidth: w,
    offsetHeight: h,
  } = image;
  const turn = parseFloat(getComputedStyle(image).getPropertyValue("--turn"));
  ctx.scale(1 / step, 1 / step);
  ctx.translate(left + w / 2, top);
  ctx.rotate((turn * Math.PI) / 180);
  ctx.drawImage(image, -w / 2, -h / 2, w, h);

  const pixels = ctx.getImageData(0, 0, cols, rows).data;
  const cells = [];
  for (let row = 0; row < rows; row++) {
    for (let col = 0; col < cols; col++) {
      const index = (row * cols + col) * 4;
      const alpha = pixels[index + 3] / 255;
      const seed = noise(col, row);
      const x = col * step;
      const y = row * step;
      if (!alpha && (seed < 0.948 || x < width * 0.25)) continue;
      const green = pixels[index + 1];
      const tone = alpha
        ? green < 90
          ? 1
          : green < 150
            ? 2
            : green < 190
              ? 4
              : 5
        : 3 + Math.floor(noise(row, col) * 4);
      const phase =
        12 * (x / width + y / height) + 1.45 * Math.sin((19 * y) / height);
      const strength = alpha
        ? 0.62 + 0.38 * alpha
        : 0.22 + 0.15 * noise(row, col);
      cells.push({ x, y, seed, phase, tone, strength, energy: 0 });
    }
  }
  return cells;
}

type Point = { x: number; y: number };

export function renderBough(
  canvas: HTMLCanvasElement,
  image: HTMLImageElement,
  reduced: boolean,
) {
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  const events = new AbortController();
  let visible = false;
  let frame = 0,
    last = 0,
    time = 0,
    deadline = 0,
    step = 0;
  let cells: ReturnType<typeof sample> = [];
  let pointer: Point | undefined, previous: Point | undefined;

  function draw(dt: number) {
    if (!ctx) return;
    time += dt;
    ctx.clearRect(0, 0, canvas.clientWidth, canvas.clientHeight);
    const start = previous ?? pointer;
    const dx = pointer && start ? pointer.x - start.x : 0;
    const dy = pointer && start ? pointer.y - start.y : 0;
    const distance2 = dx * dx + dy * dy;
    const radius = step * 24 + Math.min(50, Math.sqrt(distance2) * 0.5);
    const decay = Math.exp(-dt * 3.2);
    const paths = palette.map(() => new Path2D());
    for (const cell of cells) {
      const { x, y, seed, phase, strength, tone } = cell;
      let light = 0;
      if (pointer && start) {
        const t = distance2
          ? Math.min(
              1,
              Math.max(
                0,
                ((x - start.x) * dx + (y - start.y) * dy) / distance2,
              ),
            )
          : 0;
        const u = x - start.x - t * dx,
          v = y - start.y - t * dy;
        light = Math.max(0, 1 - (u * u + v * v) / (radius * radius));
      }
      cell.energy = Math.max(cell.energy * decay, light * light);
      const wave =
        Math.sin(phase - time * 1.9) * 0.6 + Math.sin(y * 0.027 + time) * 0.4;
      const shift = (seed - 0.32) * 0.58 + 0.5 * wave;
      const color = Math.min(
        7,
        Math.max(0, tone + Math.round(shift * 2 + cell.energy * 4)),
      );
      const size =
        step *
        Math.min(0.98, (0.818 + shift * 0.21) * strength + cell.energy * 0.52);
      const inset = (step - size) / 2;
      paths[color].rect(x + inset, y + inset, size, size);
    }
    previous = pointer;
    paths.forEach((path, index) => {
      ctx.fillStyle = palette[index];
      ctx.fill(path);
    });
  }

  function resize() {
    const { clientWidth: width, clientHeight: height } = canvas;
    if (!ctx || !width || !height) return;
    const ratio = Math.min(2, devicePixelRatio || 1, 2400 / width);
    canvas.width = Math.round(width * ratio);
    canvas.height = Math.round(height * ratio);
    ctx.setTransform(canvas.width / width, 0, 0, canvas.height / height, 0, 0);
    step = Math.max(4, Math.round(width / 245));
    cells = sample(image, width, height, step);
    draw(0);
  }

  function tick(now: number) {
    frame = 0;
    if (now - last >= 1000 / 30) {
      draw(Math.min(0.08, (now - last) / 1000));
      last = now;
    }
    if (now < deadline) frame = requestAnimationFrame(tick);
  }
  function animate(duration: number) {
    if (reduced || !visible || document.hidden) return;
    const now = performance.now();
    deadline = Math.max(deadline, now + duration);
    if (!frame) {
      last = now;
      frame = requestAnimationFrame(tick);
    }
  }
  function restart() {
    cancelAnimationFrame(frame);
    previous = pointer = undefined;
    frame = deadline = 0;
    animate(4200);
  }
  function move(event: PointerEvent) {
    if (reduced) return;
    pointer = { x: event.offsetX, y: event.offsetY };
    animate(2100);
  }
  function leave() {
    pointer = undefined;
    animate(2100);
  }
  resize();
  if (!cells.length) return;
  const sizes = new ResizeObserver(resize);
  const visibility = new IntersectionObserver(([entry]) => {
    visible = !!entry?.isIntersecting;
    restart();
  });
  sizes.observe(canvas);
  visibility.observe(canvas);
  const { signal } = events;
  document.addEventListener("visibilitychange", restart, { signal });
  canvas.addEventListener("pointerdown", move, { signal });
  canvas.addEventListener("pointermove", move, { signal });
  canvas.addEventListener("pointerleave", leave, { signal });
  canvas.addEventListener("pointercancel", leave, { signal });

  return {
    setReduced(value: boolean) {
      reduced = value;
      restart();
      if (reduced) {
        for (const cell of cells) cell.energy = 0;
        draw(0);
      }
    },
    destroy() {
      events.abort();
      cancelAnimationFrame(frame);
      sizes.disconnect();
      visibility.disconnect();
    },
  };
}
