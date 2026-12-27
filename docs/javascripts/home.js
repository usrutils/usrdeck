/*
 * SPDX-FileCopyrightText: 2026 Arne K.
 * SPDX-License-Identifier: EUPL-1.2
 *
 * The first page: the window of usrdeck in layers, drawn with WebGL 2, and the pages of a deck
 * that can be switched. No libraries. Without WebGL or with reduced motion the page keeps its
 * still pictures.
 */
(() => {
  "use strict";

  const root = document.documentElement;
  const clamp = (x, a = 0, b = 1) => Math.min(b, Math.max(a, x));
  const mix = (a, b, t) => a + (b - a) * t;
  const smooth = (x) => x * x * (3 - 2 * x);
  const out = (x) => 1 - (1 - x) ** 4;
  const rgb = (hex) => [16, 8, 0].map((shift) => ((hex >> shift) & 255) / 255);

  // ---------------------------------------------------------------- the scene

  // Everything is measured in pixels of the real window, which is 1200 x 780.
  const W = 1200;
  const H = 780;
  const PANEL = [193, 73, 552, 411];

  // rect: x, y, width, height in the window. z: height when open. dx, dy: where it moves to.
  const KEYS = [0x1d4ed8, 0xf59e0b, 0x2b2b2b, 0x2b2b2b, 0x2b2b2b, 0xb91c1c, 0x0f766e, 0x6d28d9];
  const PARTS = [
    { rect: [0, 0, W, H], r: 12, t: 12, z: 30, picture: "plate" },
    { rect: [8, 52, 920, 720], r: 12, t: 8, z: 105, picture: "plate" },
    { rect: PANEL, r: 14, t: 14, z: 190, picture: "panel" },
    { rect: [8, 504, 920, 268], r: 10, t: 8, z: 230, dx: -26, dy: 58, picture: "window" },
    { rect: [933, 50, 261, 724], r: 10, t: 8, z: 250, dx: 48, picture: "window" },
    ...[[213.5, 303.5, 108], [322.5, 303.5, 208], [529, 299, 200, 71.5]].map(([x, y, w, h = 63.5], i) => (
      { rect: [x, y, w, h], r: 6, t: 9, z: 244 + i * 12, picture: "window" })),
    ...[0, 1, 2, 3].map((i) => (
      { rect: [246.5 + i * 128, 403.5, 61, 61], r: 30.5, t: 40, z: 226, round: 14, side: rgb(0x383838), picture: "window" })),
    ...KEYS.map((color, i) => (
      { rect: [233.5 + (i % 4) * 128, i < 4 ? 93.5 : 198.5, 86.5, 86], r: 9, t: 16, z: 282, key: true, side: rgb(color), picture: "window" })),
  ];
  const COUNT = PARTS.length;
  const WIDTHS = { window: 1200, plate: 1200, panel: 552 };

  const COLORS = {
    dark: { side: [0.13, 0.13, 0.13], edge: [0.42, 0.43, 0.42], shade: 0.62, ground: 0.6 },
    light: { side: [0.76, 0.77, 0.76], edge: [1, 1, 1], shade: 0.3, ground: 0.2 },
  };
  const FAR = 3600;

  const VERTEX = `#version 300 es
  layout(location=0) in vec3 aPos; layout(location=1) in vec3 aNormal; layout(location=2) in vec2 aUv;
  uniform mat3 uTurn; uniform vec3 uMove, uPlace; uniform vec2 uView; uniform float uThick;
  out vec3 vPos, vNormal; out vec2 vUv; out float vFace;
  void main() {
    vec3 p = aPos * vec3(1., 1., uThick) + uMove;
    vec3 w = uTurn * p * uPlace.z;
    vPos = p; vNormal = aNormal; vUv = aUv; vFace = step(.99, aNormal.z);
    float d = 1. - w.z / ${FAR}.;
    // The middle of the window stays at its place on the screen, whatever the depth is.
    gl_Position = vec4((w.xy + uPlace.xy * d) * 2. / uView, -w.z / 6000. * d, d);
  }`;

  const FRAGMENT = `#version 300 es
  precision highp float;
  in vec3 vPos, vNormal; in vec2 vUv; in float vFace;
  uniform mat3 uTurn; uniform sampler2D uTexture; uniform vec3 uSide, uEdge, uLight;
  uniform vec4 uBox[${COUNT}]; uniform vec3 uHeight[${COUNT}];
  uniform float uShade, uGround; uniform int uCount;
  out vec4 color;
  float box(vec2 p, vec2 b, float r) { vec2 q = abs(p) - b + r; return min(max(q.x, q.y), 0.) + length(max(q, 0.)) - r; }
  void main() {
    vec3 n = normalize(uTurn * vNormal);
    // 1 for a face that looks at the viewer, so a closed window has the colors of the picture.
    float light = clamp(1. + (dot(n, uLight) - uLight.z) * .5, .3, 1.3);
    vec3 toLight = transpose(uTurn) * uLight; vec2 slope = toLight.xy / max(toLight.z, .4);
    float lit = 1.;
    for (int i = 0; i < uCount; i++) {
      float up = uHeight[i].x - vPos.z;
      if (up < .5) continue;
      float soft = 3. + up * .3;
      float s = 1. - smoothstep(-soft, soft, box(vPos.xy + slope * up - uBox[i].xy, uBox[i].zw, uHeight[i].y));
      lit *= 1. - s * uHeight[i].z * uShade / (1. + up * .002);
    }
    if (uGround > 0.) { color = vec4(0., 0., 0., (1. - lit) * uGround); return; }
    vec3 c = vFace > .5 ? texture(uTexture, vUv).rgb : mix(uSide, uEdge, step(.3, vNormal.z));
    color = vec4(c * light * lit, 1.);
  }`;

  /** A plate with a small bevel. The outline runs counterclockwise around the middle. */
  function plate(outline, t, bevel, uv) {
    const v = [];
    const n = outline.length;
    const side = ([ax, ay], [bx, by]) => {
      const l = Math.hypot(bx - ax, by - ay) || 1;
      return [(by - ay) / l, (ax - bx) / l];
    };
    const inner = outline.map((point, i) => {
      const a = side(outline[(i + n - 1) % n], point);
      const b = side(point, outline[(i + 1) % n]);
      const k = bevel / (1 + a[0] * b[0] + a[1] * b[1]);
      return [point[0] - (a[0] + b[0]) * k, point[1] - (a[1] + b[1]) * k];
    });
    const add = ([x, y], z, nx, ny, nz) => v.push(x, y, z, nx, ny, nz, ...uv(x, y));
    const quad = (a, b, c, d, [nx, ny], z0, z1, nz) => {
      const f = Math.hypot(1, nz);
      for (const [p, z] of [[a, z0], [b, z0], [d, z1], [a, z0], [d, z1], [c, z1]]) add(p, z, nx / f, ny / f, nz / f);
    };
    for (let i = 0; i < n; i++) {
      const j = (i + 1) % n;
      const own = side(outline[i], outline[j]);
      for (const point of [[0, 0], inner[i], inner[j]]) add(point, t, 0, 0, 1);
      quad(outline[i], outline[j], inner[i], inner[j], own, t - bevel, t, 1);
      quad(outline[i], outline[j], outline[i], outline[j], own, 0, t - bevel, 0);
    }
    return new Float32Array(v);
  }

  function rounded(w, h, r, steps = 6) {
    const [x, y] = [w / 2 - r, h / 2 - r];
    return [[x, y], [-x, y], [-x, -y], [x, -y]].flatMap(([cx, cy], quarter) =>
      // A circle has no straight part between two corners, so its points must not repeat.
      Array.from({ length: x || y ? steps + 1 : steps }, (_, i) => {
        const angle = (quarter + i / steps) * Math.PI / 2;
        return [cx + Math.cos(angle) * r, cy + Math.sin(angle) * r];
      }));
  }

  /** Loads a picture in the first format the browser knows. */
  function loadPicture(folder, name, theme, large) {
    const picture = document.createElement("picture");
    const file = (width, end) => `${folder}${name}-${theme}-${width}.${end}`;
    for (const end of ["avif", "webp"]) {
      const source = document.createElement("source");
      source.type = `image/${end}`;
      source.srcset = file(WIDTHS[name] * (large ? 2 : 1), end);
      picture.append(source);
    }
    const image = new Image();
    picture.append(image);
    return new Promise((done, fail) => {
      image.onload = () => done(image);
      image.onerror = fail;
      image.src = file(WIDTHS[name], "png");
    });
  }

  function startScene(hero) {
    const canvas = hero.querySelector("canvas");
    const still = hero.querySelector(".closed");
    const gl = canvas.getContext("webgl2", { antialias: true, alpha: true });
    if (!gl) return false;

    const program = gl.createProgram();
    for (const [type, source] of [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, FRAGMENT]]) {
      const shader = gl.createShader(type);
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      gl.attachShader(program, shader);
    }
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) return false;
    gl.useProgram(program);
    const u = {};
    for (let i = 0; i < gl.getProgramParameter(program, gl.ACTIVE_UNIFORMS); i++) {
      const { name } = gl.getActiveUniform(program, i);
      u[name.replace("[0]", "")] = gl.getUniformLocation(program, name);
    }

    const mesh = (data) => {
      const array = gl.createVertexArray();
      gl.bindVertexArray(array);
      gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
      gl.bufferData(gl.ARRAY_BUFFER, data, gl.STATIC_DRAW);
      for (const [at, size, offset] of [[0, 3, 0], [1, 3, 12], [2, 2, 24]]) {
        gl.enableVertexAttribArray(at);
        gl.vertexAttribPointer(at, size, gl.FLOAT, false, 32, offset);
      }
      return { array, count: data.length / 8 };
    };

    const parts = PARTS.map((part) => {
      const [x, y, w, h] = part.rect;
      const [px, py, pw, ph] = part.picture === "panel" ? PANEL : [0, 0, W, H];
      const uv = (ax, ay) => [(x + w / 2 + ax - px) / pw, (y + h / 2 - ay - py) / ph];
      return {
        ...part,
        mesh: mesh(plate(rounded(w, h, part.r, part.round), part.t, 1.2, uv)),
        center: [x + w / 2 - W / 2, H / 2 - y - h / 2],
        down: 0,
      };
    });
    const ground = mesh(new Float32Array([[-1, -1], [1, -1], [1, 1], [-1, -1], [1, 1], [-1, 1]]
      .flatMap(([x, y]) => [x * 1700, y * 1500, 0, 0, 0, 1, 0, 0])));

    const sharp = gl.getExtension("EXT_texture_filter_anisotropic");
    const known = {};
    const pictures = (theme) => known[theme] ??= (async () => {
      const large = canvas.clientWidth * Math.min(devicePixelRatio, 2) > 1100;
      const names = Object.keys(WIDTHS);
      const images = await Promise.all(names.map((name) => loadPicture(hero.dataset.pictures, name, theme, large)));
      return Object.fromEntries(images.map((image, i) => {
        const texture = gl.createTexture();
        gl.bindTexture(gl.TEXTURE_2D, texture);
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, image);
        gl.generateMipmap(gl.TEXTURE_2D);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
        if (sharp) gl.texParameterf(gl.TEXTURE_2D, sharp.TEXTURE_MAX_ANISOTROPY_EXT, 8);
        return [names[i], texture];
      }));
    })();

    // State

    let shown = null;
    let theme = "dark";
    let size = [1, 1];
    let header = 0;
    let below = 0;
    let goal = 0;
    let scroll = 0;
    let born = 0;
    let frame = 0;
    let before = 0;
    let visible = true;
    // Waves that run through the keys, from a place in the window and since a time.
    let waves = [];
    let welcomed = false;
    // Where the scene is, for finding the key under the pointer.
    let view = null;
    let over = -1;
    const hand = { x: 0, y: 0, gx: 0, gy: 0 };

    const wake = () => {
      if (!frame && visible && shown) frame = requestAnimationFrame(draw);
    };
    const read = () => {
      const run = hero.offsetHeight - size[1];
      goal = run > 0 ? clamp(window.scrollY / run / 0.9) : 0;
      wake();
    };
    const measure = () => {
      const { clientWidth: w, clientHeight: h } = canvas;
      // At most 4 million pixels, so that slow graphics keep up on large screens.
      const scale = Math.min(devicePixelRatio || 1, 2, Math.sqrt(4e6 / Math.max(w * h, 1)));
      size = [w, h];
      canvas.width = Math.round(w * scale);
      canvas.height = Math.round(h * scale);
      header = document.querySelector(".md-header")?.offsetHeight ?? 0;
      hero.style.setProperty("--head", `${header}px`);
      // On narrow screens the scene has the room under the text.
      const text = hero.querySelector(".intro");
      below = text.offsetTop + text.offsetHeight;
      read();
    };

    /** Around the long axis of the screen after around the middle of the window, by columns. */
    const turn = (ax, az) => {
      const [cx, sx, cz, sz] = [Math.cos(ax), Math.sin(ax), Math.cos(az), Math.sin(az)];
      return [cz, cx * sz, sx * sz, -sz, cx * cz, sx * cz, 0, -sx, cx];
    };

    /** Follows a point of the screen into the scene, down to the height of the keys. */
    function keyAt(clientX, clientY) {
      if (!view || scroll > 0.5) return -1;
      const { turned: m, x, y, s } = view;
      const at = canvas.getBoundingClientRect();
      const qx = clientX - at.left - size[0] / 2 - x;
      const qy = size[1] / 2 - (clientY - at.top) - y;
      const z = 298;
      const row = (axis, q) => [0, 1, 2].map((i) => s * (m[i * 3 + axis] + (q * m[i * 3 + 2]) / FAR));
      const [a, b, c] = row(0, qx);
      const [d, e, f] = row(1, qy);
      const det = a * e - b * d;
      const px = ((qx - c * z) * e - b * (qy - f * z)) / det;
      const py = (a * (qy - f * z) - d * (qx - c * z)) / det;
      return parts.findIndex((part) => part.key
        && Math.abs(px - part.center[0]) < part.rect[2] / 2 && Math.abs(py - part.center[1]) < part.rect[3] / 2);
    }

    function draw(now) {
      frame = 0;
      const step = Math.min(50, now - before);
      before = now;
      born ||= now;
      const follow = 1 - Math.exp(-step / 85);
      scroll += (goal - scroll) * follow;
      if (Math.abs(goal - scroll) < 0.0003) scroll = goal;
      hand.x += (hand.gx - hand.x) * follow * 0.5;
      hand.y += (hand.gy - hand.y) * follow * 0.5;

      const age = (now - born) / 1900;
      const enter = out(clamp(age));
      const open = 1 - smooth(clamp(scroll));
      const close = 1 - open;
      if (!welcomed && age > 0.75) {
        welcomed = true;
        waves.push({ from: [-520, 330], since: now, force: 1 });
      }
      waves = waves.filter((wave) => now - wave.since < 1600);

      // Where the window is on the screen, open and closed.
      const [w, h] = size;
      const wide = w >= 900;
      const room = Math.max(h - below, 170);
      const s1 = Math.min(1000 / W, w * 0.9 / W, (h - header) * 0.8 / H);
      const s0 = wide ? Math.min(w * 0.44 / W, h * 0.8 / H, 1.05) : Math.min(w * 0.74 / W, room / 800);
      const s = mix(s0 * mix(0.92, 1, enter), s1, close);
      const x = wide ? mix(w * 0.205, 0, close) : 0;
      const y = mix(wide ? -h * 0.07 : h / 2 - below - room * 0.56, -header / 2, close);
      const lean = open * mix(0.6, 1, enter);
      const turned = turn(lean * (-0.86 + hand.y * 0.07), lean * (-0.42 + hand.x * 0.12));
      view = { turned, x, y, s };

      const colors = COLORS[theme];
      gl.viewport(0, 0, canvas.width, canvas.height);
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
      gl.enable(gl.DEPTH_TEST);
      gl.uniformMatrix3fv(u.uTurn, false, turned);
      gl.uniform3f(u.uPlace, x, y, s);
      gl.uniform2f(u.uView, w, h);
      gl.uniform3f(u.uLight, -0.389, 0.463, 0.797);
      gl.uniform1f(u.uShade, colors.shade);

      const boxes = new Float32Array(COUNT * 4);
      const heights = new Float32Array(COUNT * 3);
      let moving = false;
      const placed = parts.map((part, i) => {
        // The top parts leave first and arrive last.
        const order = i / COUNT;
        const arrive = out(clamp(age * 1.6 - 0.05 - order * 0.55));
        const lift = smooth(clamp(open * 1.35 - 0.35 * (1 - order))) * arrive;
        const down = part.key && i === over ? 1 : 0;
        part.down += (down - part.down) * (1 - Math.exp(-step / 55));
        if (Math.abs(down - part.down) > 0.004) moving = true;
        let z = part.z - part.down * 56;
        if (part.key) {
          for (const { from, since, force } of waves) {
            const t = (now - since) / 1000;
            const d = Math.hypot(part.center[0] - from[0], part.center[1] - from[1]);
            z += 70 * force * Math.exp(-(((t * 780 - d) / 95) ** 2)) * Math.exp(-t * 0.9);
          }
        }
        const at = [
          part.center[0] + (part.dx || 0) * lift,
          part.center[1] - (part.dy || 0) * lift,
          mix(0.5 + Math.min(i, 3) * 1.4, z, lift),
        ];
        boxes.set([at[0], at[1], part.rect[2] / 2, part.rect[3] / 2], i * 4);
        heights.set([at[2], part.r, i ? Math.min(1, lift * 3) : open], i * 3);
        return [part, at, mix(0.08, 1, lift)];
      });
      gl.uniform4fv(u.uBox, boxes);
      gl.uniform3fv(u.uHeight, heights);

      const put = (what, at, thick) => {
        gl.uniform3f(u.uMove, ...at);
        gl.uniform1f(u.uThick, thick);
        gl.bindVertexArray(what.array);
        gl.drawArrays(gl.TRIANGLES, 0, what.count);
      };
      gl.uniform1f(u.uGround, 0);
      gl.uniform1i(u.uCount, COUNT);
      for (const [part, at, thick] of placed) {
        gl.uniform3fv(u.uSide, part.side || colors.side);
        gl.uniform3fv(u.uEdge, part.side ? part.side.map((v) => Math.min(1, v * 1.25 + 0.14)) : colors.edge);
        gl.bindTexture(gl.TEXTURE_2D, shown[part.picture]);
        put(part.mesh, at, thick);
      }
      if (open > 0.02) {
        gl.enable(gl.BLEND);
        gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
        gl.uniform1f(u.uGround, colors.ground * open);
        // Only the large parts throw a shadow on the ground. The others are inside of theirs.
        gl.uniform1i(u.uCount, 5);
        put(ground, [0, 0, -70], 1);
        gl.disable(gl.BLEND);
      }

      // The real picture takes over when everything is in place.
      still.style.setProperty("--width", `${W * s1}px`);
      still.classList.toggle("there", scroll > 0.985);
      canvas.style.opacity = clamp(age * 4);

      const busy = age < 1.6 || moving || waves.length || scroll !== goal
        || Math.abs(hand.gx - hand.x) + Math.abs(hand.gy - hand.y) > 0.002;
      if (busy) wake();
    }

    const useTheme = async () => {
      const wanted = document.body.dataset.mdColorScheme === "default" ? "light" : "dark";
      const loaded = await pictures(wanted);
      theme = wanted;
      shown = loaded;
      wake();
    };
    const giveUp = () => root.classList.remove("moving");

    new MutationObserver(() => useTheme().catch(giveUp)).observe(document.body, { attributeFilter: ["data-md-color-scheme"] });
    new ResizeObserver(measure).observe(canvas);
    addEventListener("scroll", read, { passive: true });
    hero.addEventListener("pointermove", (event) => {
      if (event.pointerType === "mouse") {
        hand.gx = clamp(event.clientX / size[0] * 2 - 1, -1, 1);
        hand.gy = clamp(event.clientY / size[1] * 2 - 1, -1, 1);
        over = keyAt(event.clientX, event.clientY);
      }
      wake();
    }, { passive: true });
    hero.addEventListener("click", (event) => {
      const key = keyAt(event.clientX, event.clientY);
      if (key < 0) return;
      waves.push({ from: parts[key].center, since: performance.now(), force: 1.2 });
      wake();
    });
    hero.addEventListener("pointerleave", () => {
      hand.gx = hand.gy = 0;
      over = -1;
      wake();
    });
    new IntersectionObserver(([entry]) => {
      visible = entry.isIntersecting;
      wake();
    }).observe(hero);
    canvas.addEventListener("webglcontextlost", giveUp);

    measure();
    useTheme().catch(giveUp);
    return true;
  }

  const hero = document.querySelector(".hero");
  if (root.classList.contains("moving") && !startScene(hero)) root.classList.remove("moving");
  matchMedia("(prefers-reduced-motion: reduce)").addEventListener("change", () => location.reload());

  // ------------------------------------------------ pages of the deck, chosen like tabs

  const pages = document.querySelector(".pages");
  const tabs = [...pages.querySelectorAll("[role=tab]")];
  const panels = [...pages.querySelectorAll(".page")];
  const pick = (ix) => {
    tabs.forEach((tab, i) => {
      tab.setAttribute("aria-selected", i === ix);
      tab.tabIndex = i === ix ? 0 : -1;
    });
    panels.forEach((panel, i) => {
      panel.classList.toggle("before", i < ix);
      panel.classList.toggle("after", i > ix);
      panel.inert = i !== ix;
    });
  };
  tabs.forEach((tab, ix) => tab.addEventListener("click", () => pick(ix)));
  pages.querySelector("[role=tablist]").addEventListener("keydown", (event) => {
    const now = tabs.indexOf(document.activeElement);
    const next = { ArrowRight: now + 1, ArrowDown: now + 1, ArrowLeft: now - 1, ArrowUp: now - 1, Home: 0, End: -1 }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    const ix = (next + tabs.length) % tabs.length;
    pick(ix);
    tabs[ix].focus();
  });
  pick(0);
  pages.classList.add("ready");
})();
