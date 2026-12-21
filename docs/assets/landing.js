/* Motion Studio landing page — small, dependency-free interactions. */
(function () {
  'use strict';

  var root = document.documentElement;

  /* Theme toggle */
  var toggle = document.getElementById('theme-toggle');
  var themeMeta = document.querySelector('meta[name="theme-color"]');

  function syncThemeUi() {
    var dark = root.dataset.theme !== 'light';
    if (toggle) {
      var label = dark ? 'Switch to light theme' : 'Switch to dark theme';
      toggle.setAttribute('aria-label', label);
      toggle.title = label;
    }
    if (themeMeta) themeMeta.setAttribute('content', dark ? '#09090b' : '#f5f0e7');
  }

  if (toggle) {
    syncThemeUi();
    toggle.addEventListener('click', function () {
      var next = root.dataset.theme === 'light' ? 'dark' : 'light';
      root.dataset.theme = next;
      try { localStorage.setItem('ms-theme', next); } catch (e) {}
      syncThemeUi();
    });
  }

  /* Nav border on scroll */
  var nav = document.querySelector('.nav');
  if (nav) {
    var onScroll = function () { nav.classList.toggle('is-scrolled', window.scrollY > 8); };
    onScroll();
    window.addEventListener('scroll', onScroll, { passive: true });
  }

  /* Scroll reveal */
  var revealEls = Array.prototype.slice.call(document.querySelectorAll('.reveal'));
  if ('IntersectionObserver' in window) {
    var io = new IntersectionObserver(function (entries) {
      entries.forEach(function (entry) {
        if (entry.isIntersecting) {
          entry.target.classList.add('in');
          io.unobserve(entry.target);
        }
      });
    }, { threshold: 0.12, rootMargin: '0px 0px -6% 0px' });
    revealEls.forEach(function (el) { io.observe(el); });
  } else {
    revealEls.forEach(function (el) { el.classList.add('in'); });
  }

  /* Subtle pointer tilt on the workspace frame */
  var stage = document.querySelector('.hero-stage');
  var workspace = document.getElementById('workspace');
  var finePointer = window.matchMedia('(hover: hover) and (pointer: fine)').matches;
  var reduceMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  if (stage && workspace && finePointer && !reduceMotion) {
    stage.addEventListener('pointermove', function (event) {
      var rect = workspace.getBoundingClientRect();
      var px = (event.clientX - rect.left) / rect.width - 0.5;
      var py = (event.clientY - rect.top) / rect.height - 0.5;
      var rx = Math.max(-1.6, Math.min(1.6, -py * 2.2));
      var ry = Math.max(-2.2, Math.min(2.2, px * 2.6));
      workspace.style.setProperty('--rx', rx.toFixed(2) + 'deg');
      workspace.style.setProperty('--ry', ry.toFixed(2) + 'deg');
    });
    stage.addEventListener('pointerleave', function () {
      workspace.style.removeProperty('--rx');
      workspace.style.removeProperty('--ry');
    });
  }

  /* Copy build commands */
  var copyBtn = document.getElementById('copy-cmd');
  if (copyBtn) {
    var resetTimer;
    var flash = function (text, ok) {
      copyBtn.textContent = text;
      copyBtn.classList.toggle('copied', !!ok);
      window.clearTimeout(resetTimer);
      resetTimer = window.setTimeout(function () {
        copyBtn.textContent = 'Copy';
        copyBtn.classList.remove('copied');
      }, 1800);
    };
    var legacyCopy = function (text) {
      var area = document.createElement('textarea');
      area.value = text;
      area.setAttribute('readonly', '');
      area.style.position = 'fixed';
      area.style.opacity = '0';
      document.body.appendChild(area);
      area.select();
      var ok = false;
      try { ok = document.execCommand('copy'); } catch (e) {}
      document.body.removeChild(area);
      return ok;
    };
    var selectCode = function () {
      var code = document.querySelector('.terminal pre code');
      if (!code || !window.getSelection || !document.createRange) return;
      var range = document.createRange();
      range.selectNodeContents(code);
      var sel = window.getSelection();
      sel.removeAllRanges();
      sel.addRange(range);
    };
    var copyFailed = function () { selectCode(); flash('Press Ctrl+C', false); };
    copyBtn.addEventListener('click', function () {
      var text = copyBtn.getAttribute('data-copy') || '';
      if (navigator.clipboard && navigator.clipboard.writeText) {
        navigator.clipboard.writeText(text).then(
          function () { flash('Copied', true); },
          function () { if (legacyCopy(text)) flash('Copied', true); else copyFailed(); }
        );
        return;
      }
      if (legacyCopy(text)) flash('Copied', true); else copyFailed();
    });
  }
})();
