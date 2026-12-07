// Material Design 3 Expressive custom dropdown menu replacing WebKitGTK native <select>.
// Avoids WebKitGTK RenderThemeGtk light-mode button chrome in dark mode and survives
// 1 Hz snapshot updates without closing an open menu.

import { ICONS } from "./shared.js";

const instances = new Map();
let openInstance = null;

function closeOpenDropdown() {
  if (!openInstance) return;
  openInstance.close();
  openInstance = null;
}

document.addEventListener("pointerdown", (ev) => {
  if (!openInstance) return;
  if (!openInstance.wrapper.contains(ev.target)) {
    closeOpenDropdown();
  }
});

document.addEventListener("keydown", (ev) => {
  if (!openInstance) return;
  if (ev.key === "Escape") {
    ev.preventDefault();
    const trigger = openInstance.trigger;
    closeOpenDropdown();
    trigger.focus();
  } else if (ev.key === "ArrowDown" || ev.key === "ArrowUp") {
    ev.preventDefault();
    openInstance.moveFocus(ev.key === "ArrowDown" ? 1 : -1);
  }
});

export function initDropdown(selectEl) {
  if (!selectEl || instances.has(selectEl)) {
    return instances.get(selectEl);
  }

  const wrapper = document.createElement("div");
  wrapper.className = "m3-dropdown";
  selectEl.parentNode.insertBefore(wrapper, selectEl);
  wrapper.appendChild(selectEl);
  selectEl.classList.add("m3-select-native-hidden");
  selectEl.tabIndex = -1;

  const trigger = document.createElement("button");
  trigger.type = "button";
  trigger.className = "m3-dropdown-trigger";
  trigger.setAttribute("aria-haspopup", "listbox");
  trigger.setAttribute("aria-expanded", "false");
  if (selectEl.id) {
    const label = document.querySelector(`label[for="${selectEl.id}"]`);
    if (label) {
      label.addEventListener("click", (ev) => {
        ev.preventDefault();
        trigger.focus();
        inst.toggle();
      });
    }
  }

  const labelSpan = document.createElement("span");
  labelSpan.className = "m3-dropdown-label";

  const chevronSpan = document.createElement("span");
  chevronSpan.className = "m3-dropdown-chevron";
  chevronSpan.innerHTML = ICONS.chevronDown;

  trigger.append(labelSpan, chevronSpan);

  const menu = document.createElement("div");
  menu.className = "m3-dropdown-menu hidden";
  menu.setAttribute("role", "listbox");

  wrapper.append(trigger, menu);

  const inst = {
    selectEl,
    wrapper,
    trigger,
    labelSpan,
    menu,
    lastSignature: "",
    isOpen: false,

    open() {
      if (openInstance && openInstance !== inst) {
        openInstance.close();
      }
      const rect = trigger.getBoundingClientRect();
      const spaceBelow = window.innerHeight - rect.bottom;
      menu.classList.toggle("open-up", spaceBelow < 220 && rect.top > spaceBelow);

      inst.isOpen = true;
      openInstance = inst;
      wrapper.classList.add("open");
      menu.classList.remove("hidden");
      trigger.setAttribute("aria-expanded", "true");

      const selectedBtn =
        menu.querySelector(".m3-dropdown-item.selected") ||
        menu.querySelector(".m3-dropdown-item");
      if (selectedBtn) {
        selectedBtn.scrollIntoView({ block: "nearest" });
      }
    },

    close() {
      inst.isOpen = false;
      wrapper.classList.remove("open");
      menu.classList.add("hidden");
      trigger.setAttribute("aria-expanded", "false");
      if (openInstance === inst) {
        openInstance = null;
      }
    },

    toggle() {
      if (inst.isOpen) {
        inst.close();
      } else {
        inst.open();
      }
    },

    moveFocus(delta) {
      const items = Array.from(menu.querySelectorAll(".m3-dropdown-item"));
      if (items.length === 0) return;
      const curIdx = items.indexOf(document.activeElement);
      const selectedIdx = items.findIndex((el) => el.classList.contains("selected"));
      const base = curIdx >= 0 ? curIdx : Math.max(0, selectedIdx);
      const next = (base + delta + items.length) % items.length;
      items[next].focus();
    },

    sync() {
      const opts = Array.from(selectEl.options).map((o) => ({
        value: o.value,
        text: o.textContent || "",
        selected: o.selected,
      }));
      const selectedOpt = opts.find((o) => o.value === selectEl.value) || opts[0];
      labelSpan.textContent = selectedOpt ? selectedOpt.text : "";

      const sig = JSON.stringify({ value: selectEl.value, opts });
      if (sig === inst.lastSignature) {
        return;
      }
      inst.lastSignature = sig;

      menu.innerHTML = "";
      for (const opt of opts) {
        const item = document.createElement("button");
        item.type = "button";
        item.className = "m3-dropdown-item";
        item.setAttribute("role", "option");
        const isSel = opt.value === selectEl.value;
        item.classList.toggle("selected", isSel);
        item.setAttribute("aria-selected", String(isSel));

        const textSpan = document.createElement("span");
        textSpan.className = "m3-dropdown-item-text";
        textSpan.textContent = opt.text;

        const checkSpan = document.createElement("span");
        checkSpan.className = "m3-dropdown-item-check";
        if (isSel) {
          checkSpan.innerHTML = ICONS.check;
        }

        item.append(textSpan, checkSpan);
        item.addEventListener("click", () => {
          const changed = selectEl.value !== opt.value;
          selectEl.value = opt.value;
          inst.lastSignature = "";
          inst.sync();
          inst.close();
          trigger.focus();
          if (changed) {
            selectEl.dispatchEvent(new Event("change", { bubbles: true }));
          }
        });
        menu.appendChild(item);
      }
    },
  };

  trigger.addEventListener("click", () => inst.toggle());
  trigger.addEventListener("keydown", (ev) => {
    if (ev.key === "ArrowDown" || ev.key === "ArrowUp") {
      ev.preventDefault();
      if (!inst.isOpen) inst.open();
      inst.moveFocus(ev.key === "ArrowDown" ? 0 : -1);
    }
  });

  instances.set(selectEl, inst);
  inst.sync();
  return inst;
}

export function setSelectOptions(selectEl, options, selectedValue) {
  const sig = JSON.stringify({ options, selectedValue });
  if (selectEl.dataset.ncuOptionsSig !== sig) {
    selectEl.dataset.ncuOptionsSig = sig;
    selectEl.innerHTML = "";
    for (const o of options) {
      const el = document.createElement("option");
      el.value = o.value;
      el.textContent = o.label;
      if (o.value === selectedValue) {
        el.selected = true;
      }
      selectEl.appendChild(el);
    }
    selectEl.value = selectedValue;
  }
  const inst = initDropdown(selectEl);
  if (inst) {
    inst.sync();
  }
}
