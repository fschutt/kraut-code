// Navigation behavior for Kraut Code (adapted from azul/doc/templates/site-nav.js).
// Drives the sidebar drawer (.mobile-menu / #site-nav-panel), mobile orb button,
// desktop menu button, backdrop click, Escape key handling, and horizontal edge
// fading for the tab row on narrow viewports.
(function () {
  'use strict';
  var root = document.documentElement;
  var nav = document.querySelector('.navbar');
  if (!nav) return;
  root.classList.add('has-nav-js');

  var panel = document.getElementById('site-nav-panel');
  var overlay = document.querySelector('.nav-overlay');
  var triggers = Array.prototype.slice.call(
    nav.querySelectorAll('.fl-orb-menu, .fl-menu-btn')
  );
  var lastTrigger = null;

  function setExpanded(open) {
    triggers.forEach(function (btn) {
      btn.setAttribute('aria-expanded', open ? 'true' : 'false');
    });
  }

  function openDrawer(trigger) {
    lastTrigger = trigger || lastTrigger;
    document.body.classList.add('nav-open');
    if (overlay) overlay.hidden = false;
    setExpanded(true);
    if (panel) {
      var firstLink = panel.querySelector('a, button');
      if (firstLink) firstLink.focus({ preventScroll: true });
    }
  }

  function closeDrawer(restoreFocus) {
    if (!document.body.classList.contains('nav-open')) return;
    document.body.classList.remove('nav-open');
    if (overlay) overlay.hidden = true;
    setExpanded(false);
    if (restoreFocus && lastTrigger) {
      lastTrigger.focus({ preventScroll: true });
    }
  }

  triggers.forEach(function (btn) {
    btn.addEventListener('click', function () {
      if (document.body.classList.contains('nav-open')) {
        closeDrawer(true);
      } else {
        openDrawer(btn);
      }
    });
  });

  if (overlay) {
    overlay.addEventListener('click', function () {
      closeDrawer(true);
    });
  }

  if (panel) {
    panel.addEventListener('click', function (e) {
      var link = e.target.closest('a');
      if (link) {
        closeDrawer(false);
      }
    });
  }

  // Escape closes the drawer and restores focus to the trigger.
  document.addEventListener('keydown', function (e) {
    if (e.key === 'Escape' && document.body.classList.contains('nav-open')) {
      closeDrawer(true);
    }
  });

  // Reset drawer state when navigating back via bfcache.
  window.addEventListener('pageshow', function () {
    closeDrawer(false);
  });

  // Narrow viewport horizontal tab scrolling: center active tab & mark faded edges.
  var narrow = window.matchMedia ? window.matchMedia('(max-width: 900px)') : { matches: false };
  var row = nav.querySelector('.nav-links');
  if (row) {
    var edges = function () {
      var max = row.scrollWidth - row.clientWidth;
      row.classList.toggle('more-l', row.scrollLeft > 2);
      row.classList.toggle('more-r', row.scrollLeft < max - 2);
    };
    var current = row.querySelector('.fl-tab[aria-current]');
    var center = function () {
      if (!current || !narrow.matches) return;
      var box = current.parentNode.getBoundingClientRect();
      var from = row.getBoundingClientRect();
      row.scrollLeft += (box.left - from.left) - (row.clientWidth - box.width) / 2;
    };
    row.addEventListener('scroll', edges, { passive: true });
    window.addEventListener('resize', function () { center(); edges(); });
    center();
    edges();
    window.addEventListener('load', function () { center(); edges(); });
  }
})();
