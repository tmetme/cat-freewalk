(() => {
  const stage = document.querySelector('.nt-stage');
  if (!stage) return;
  const dragon = stage.querySelector('.nt-sprite');
  const pointer = stage.querySelector('.nt-mouse');
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');
  const clamp = (value, low, high) => Math.max(low, Math.min(high, value));
  let x, y, targetX, targetY, facing = 1;
  let frame, last, wave, moving = false;

  function draw() {
    dragon.style.transform = `translate(${x}px, ${y}px) scaleX(${facing})`;
  }

  function approach(now) {
    frame = 0;
    const dx = targetX - x, dy = targetY - y;
    const distance = Math.hypot(dx, dy);
    const step = Math.min(0.05, (now - last) / 1000) * Math.min(190, 25 + distance * 3);
    last = now;
    if (distance < 1 || reduced.matches) {
      x = targetX;
      y = targetY;
      moving = false;
    } else {
      x += dx * Math.min(1, step / distance);
      y += dy * Math.min(1, step / distance);
      if (Math.abs(dx) > 6) facing = Math.sign(dx);
      moving = true;
      frame = requestAnimationFrame(approach);
    }
    stage.classList.toggle('walking', moving);
    draw();
  }

  function aim(u, v, reset = false) {
    const w = stage.clientWidth, h = stage.clientHeight;
    const px = clamp(w * u, 4, w - 27), py = clamp(h * v, 3, h - 31);
    pointer.style.transform = `translate(${px}px, ${py}px)`;
    const side = dragon.offsetWidth;
    targetX = clamp(px < w * .42 ? px + 12 : px - side - 8, 0, w - side);
    targetY = clamp(py - side * .44, 0, h - side);
    if (reset || x == null) {
      x = targetX;
      y = targetY;
      draw();
    }
    if (!frame && !stage.classList.contains('catch')) {
      last = performance.now();
      frame = requestAnimationFrame(approach);
    }
  }

  function follow(e) {
    const rect = stage.getBoundingClientRect();
    aim((e.clientX - rect.left) / rect.width, (e.clientY - rect.top) / rect.height);
  }
  stage.addEventListener('pointermove', e => { if (e.pointerType === 'mouse') follow(e); });
  stage.addEventListener('pointerleave', e => { if (e.pointerType === 'mouse') aim(.68, .42); });
  stage.addEventListener('click', e => {
    if (e.detail) follow(e);
    clearTimeout(wave);
    cancelAnimationFrame(frame);
    frame = 0;
    stage.classList.remove('walking');
    stage.classList.add('catch');
    wave = setTimeout(() => {
      stage.classList.remove('catch');
      last = performance.now();
      frame = requestAnimationFrame(approach);
    }, 2150);
  });
  new ResizeObserver(() => aim(.68, .42, true)).observe(stage);
})();
