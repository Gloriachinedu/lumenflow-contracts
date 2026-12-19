/**
 * Reusable virtual scrolling module.
 *
 * Renders only the visible rows plus an overscan buffer inside a spacer
 * container. The DOM node count stays constant regardless of dataset size.
 *
 * Usage:
 *   const list = createVirtualList({
 *     container: document.getElementById('list'),
 *     itemHeight: 48,
 *     overscan: 5,
 *     renderItem: (item, index) => { ... return element; },
 *     onActiveChange: (index, item) => {},
 *   });
 *   list.setItems(items);
 */

const DEFAULT_ITEM_HEIGHT = 48;
const DEFAULT_OVERSCAN = 5;

/**
 * Create a virtual list controller.
 *
 * @param {Object} options
 * @param {HTMLElement} options.container - Scrollable container element.
 * @param {number} [options.itemHeight=48] - Fixed height of each row in px.
 * @param {number} [options.overscan=5] - Extra rows rendered above/below viewport.
 * @param {(item: any, index: number) => HTMLElement} options.renderItem - Row renderer.
 * @param {(index: number, item: any) => void} [options.onActiveChange] - Active row callback.
 * @param {string} [options.role='list'] - ARIA role for the inner list.
 * @param {string} [options.itemRole='listitem'] - ARIA role for each row.
 * @returns {Object} Virtual list controller.
 */
export function createVirtualList(options) {
  const {
    container,
    itemHeight = DEFAULT_ITEM_HEIGHT,
    overscan = DEFAULT_OVERSCAN,
    renderItem,
    onActiveChange = null,
    role = 'list',
    itemRole = 'listitem',
  } = options || {};

  if (!container) {
    throw new Error('createVirtualList: container is required');
  }
  if (typeof renderItem !== 'function') {
    throw new Error('createVirtualList: renderItem must be a function');
  }

  let items = [];
  let activeIndex = -1;
  let rangeStart = 0;
  let rangeEnd = 0;
  let rafId = null;
  let destroyed = false;

  // Spacer holds the full scroll height; viewport is translated to the
  // current offset so only the rendered window is in the DOM.
  const spacer = document.createElement('div');
  spacer.className = 'virtual-list-spacer';
  spacer.style.position = 'relative';
  spacer.style.width = '100%';
  spacer.style.overflow = 'hidden';

  const viewport = document.createElement('div');
  viewport.className = 'virtual-list-viewport';
  viewport.setAttribute('role', role);
  viewport.style.position = 'absolute';
  viewport.style.top = '0';
  viewport.style.left = '0';
  viewport.style.right = '0';
  viewport.style.willChange = 'transform';

  spacer.appendChild(viewport);
  container.appendChild(spacer);

  // Ensure the container can scroll and is focusable for keyboard nav.
  if (getComputedStyle(container).overflowY === 'visible') {
    container.style.overflowY = 'auto';
  }
  if (!container.hasAttribute('tabindex')) {
    container.setAttribute('tabindex', '0');
  }

  function getViewportHeight() {
    return container.clientHeight || 0;
  }

  function computeRange() {
    const total = items.length;
    if (total === 0) {
      return { start: 0, end: 0 };
    }
    const scrollTop = container.scrollTop;
    const viewportHeight = getViewportHeight();
    const visibleCount = Math.ceil(viewportHeight / itemHeight) || 1;

    let start = Math.floor(scrollTop / itemHeight) - overscan;
    let end = start + visibleCount + overscan * 2;

    if (start < 0) start = 0;
    if (end > total) end = total;
    if (start > end) start = end;

    return { start, end };
  }

  function createRow(item, index) {
    const row = renderItem(item, index);
    if (!(row instanceof HTMLElement)) {
      throw new Error('createVirtualList: renderItem must return an HTMLElement');
    }
    row.setAttribute('role', itemRole);
    row.dataset.virtualIndex = String(index);
    row.style.height = `${itemHeight}px`;
    row.style.boxSizing = 'border-box';
    if (index === activeIndex) {
      row.classList.add('virtual-list-item-active');
      row.setAttribute('aria-selected', 'true');
    } else {
      row.classList.remove('virtual-list-item-active');
      row.removeAttribute('aria-selected');
    }
    return row;
  }

  function render() {
    if (destroyed) return;

    const { start, end } = computeRange();
    rangeStart = start;
    rangeEnd = end;

    // Update spacer height to reflect full dataset.
    spacer.style.height = `${items.length * itemHeight}px`;

    // Position the viewport at the first rendered row.
    viewport.style.transform = `translateY(${start * itemHeight}px)`;

    // Rebuild only the visible window. Node count stays constant.
    const fragment = document.createDocumentFragment();
    for (let i = start; i < end; i += 1) {
      fragment.appendChild(createRow(items[i], i));
    }
    viewport.replaceChildren(fragment);
  }

  function scheduleRender() {
    if (rafId !== null || destroyed) return;
    rafId = requestAnimationFrame(() => {
      rafId = null;
      render();
    });
  }

  function onScroll() {
    scheduleRender();
  }

  function onResize() {
    scheduleRender();
  }

  function scrollIndexIntoView(index) {
    const top = index * itemHeight;
    const bottom = top + itemHeight;
    const scrollTop = container.scrollTop;
    const viewportHeight = getViewportHeight();

    if (top < scrollTop) {
      container.scrollTop = top;
    } else if (bottom > scrollTop + viewportHeight) {
      container.scrollTop = bottom - viewportHeight;
    }
  }

  function setActiveIndex(index, { scroll = true, focus = true } = {}) {
    if (items.length === 0) {
      activeIndex = -1;
      return;
    }
    const clamped = Math.max(0, Math.min(index, items.length - 1));
    if (clamped === activeIndex) {
      if (scroll) scrollIndexIntoView(clamped);
      return;
    }
    activeIndex = clamped;

    if (scroll) {
      scrollIndexIntoView(activeIndex);
    }

    // Re-render so the active class is applied to the correct row.
    render();

    if (focus) {
      const row = viewport.querySelector(`[data-virtual-index="${activeIndex}"]`);
      if (row) {
        row.focus({ preventScroll: true });
      }
    }

    if (typeof onActiveChange === 'function') {
      onActiveChange(activeIndex, items[activeIndex]);
    }
  }

  function onKeyDown(event) {
    if (items.length === 0) return;

    switch (event.key) {
      case 'ArrowDown': {
        event.preventDefault();
        const next = activeIndex < 0 ? 0 : activeIndex + 1;
        setActiveIndex(next);
        break;
      }
      case 'ArrowUp': {
        event.preventDefault();
        const prev = activeIndex < 0 ? 0 : activeIndex - 1;
        setActiveIndex(prev);
        break;
      }
      case 'Home': {
        event.preventDefault();
        setActiveIndex(0);
        break;
      }
      case 'End': {
        event.preventDefault();
        setActiveIndex(items.length - 1);
        break;
      }
      case 'PageDown': {
        event.preventDefault();
        const page = Math.max(1, Math.floor(getViewportHeight() / itemHeight));
        setActiveIndex((activeIndex < 0 ? 0 : activeIndex) + page);
        break;
      }
      case 'PageUp': {
        event.preventDefault();
        const page = Math.max(1, Math.floor(getViewportHeight() / itemHeight));
        setActiveIndex((activeIndex < 0 ? 0 : activeIndex) - page);
        break;
      }
      default:
        break;
    }
  }

  container.addEventListener('scroll', onScroll, { passive: true });
  container.addEventListener('keydown', onKeyDown);
  window.addEventListener('resize', onResize);

  // Initial render.
  render();

  return {
    /**
     * Replace the dataset and re-render.
     * @param {Array} newItems
     */
    setItems(newItems) {
      items = Array.isArray(newItems) ? newItems : [];
      if (activeIndex >= items.length) {
        activeIndex = items.length - 1;
      }
      container.scrollTop = 0;
      render();
    },

    /** Get the current dataset. */
    getItems() {
      return items;
    },

    /** Get the active index (-1 when none). */
    getActiveIndex() {
      return activeIndex;
    },

    /** Programmatically set the active index. */
    setActiveIndex,

    /** Force a re-render (e.g. after item data changed in place). */
    refresh() {
      render();
    },

    /** Scroll to a specific index without changing active state. */
    scrollToIndex(index) {
      if (items.length === 0) return;
      const clamped = Math.max(0, Math.min(index, items.length - 1));
      scrollIndexIntoView(clamped);
      scheduleRender();
    },

    /** Current rendered range [start, end). */
    getRenderedRange() {
      return { start: rangeStart, end: rangeEnd };
    },

    /** Tear down listeners and DOM. */
    destroy() {
      if (destroyed) return;
      destroyed = true;
      if (rafId !== null) {
        cancelAnimationFrame(rafId);
        rafId = null;
      }
      container.removeEventListener('scroll', onScroll);
      container.removeEventListener('keydown', onKeyDown);
      window.removeEventListener('resize', onResize);
      if (spacer.parentNode === container) {
        container.removeChild(spacer);
      }
      viewport.replaceChildren();
    },
  };
}

export default createVirtualList;