"use strict";

const invoke = window.__TAURI__.core.invoke;
const listen = window.__TAURI__.event.listen;
const appWindow = window.__TAURI__.window.getCurrentWindow();

const $ = (id) => document.getElementById(id);
const el = (tag, cls, text) => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
};

const VISF_KEYBIND_GROUPS = [
  {
    title: "Mandy 约会与邀约提示",
    items: [
      ["spend_time", "与 Mandy 共度时光（发起）"],
      ["send_home", "送 Mandy 回家（离开）"],
      ["open_modal", "打开选项对话框"],
      ["quick_start", "快速开始 / 重播"],
      ["end_scene", "结束场景"],
    ],
  },
  {
    title: "场景控制",
    items: [
      ["next_stage", "下一阶段"],
      ["prev_stage", "上一阶段"],
      ["next_pack", "下一个动画包"],
      ["prev_pack", "上一个动画包"],
      ["speed_up", "加速"],
      ["speed_down", "减速"],
      ["cycle_camera", "切换镜头"],
      ["cycle_outfit", "切换服装"],
    ],
  },
  {
    title: "位置调整与勃起",
    items: [
      ["kb_move_mod", "按住以移动 / 抬起 / 旋转场景（WASD + 鼠标）"],
      ["nudge_target", "切换移动目标"],
      ["nudge_forward", "向前移动"],
      ["nudge_back", "向后移动"],
      ["nudge_left", "向左移动"],
      ["nudge_right", "向右移动"],
      ["nudge_up", "向上移动"],
      ["nudge_down", "向下移动"],
      ["nudge_rot_left", "向左旋转"],
      ["nudge_rot_right", "向右旋转"],
      ["nudge_reset", "重置位置"],
      ["erect_up", "勃起角度上调"],
      ["erect_down", "勃起角度下调"],
    ],
  },
  {
    title: "环绕镜头（键盘）",
    items: [
      ["cam_yaw_left", "向左环绕"],
      ["cam_yaw_right", "向右环绕"],
      ["cam_pitch_up", "向上环绕"],
      ["cam_pitch_down", "向下环绕"],
      ["cam_zoom_in", "放大"],
      ["cam_zoom_out", "缩小"],
    ],
  },
];

const VISF_PADBIND_GROUPS = [
  {
    title: "Mandy 约会与邀约（手柄）",
    items: [
      ["pad_spend_time", "与 Mandy 共度时光（发起）"],
      ["pad_send_home", "送 Mandy 回家（离开）"],
      ["pad_open_modal", "打开选项对话框"],
      ["pad_quick_start", "快速开始 / 重播"],
      ["pad_end_scene", "结束场景"],
    ],
  },
  {
    title: "场景控制（手柄）",
    items: [
      ["pad_next_stage", "下一阶段"],
      ["pad_prev_stage", "上一阶段"],
      ["pad_next_pack", "下一个动画包"],
      ["pad_prev_pack", "上一个动画包"],
      ["pad_speed_up", "加速"],
      ["pad_speed_down", "减速"],
      ["pad_cycle_camera", "切换镜头"],
      ["pad_cycle_outfit", "切换服装"],
    ],
  },
  {
    title: "位置调整与勃起（手柄）",
    items: [
      ["pad_move_mod", "按住以移动 / 抬起 / 旋转场景"],
      ["pad_reset_pos", "重置场景位置"],
      ["pad_erect_up", "勃起角度上调"],
      ["pad_erect_down", "勃起角度下调"],
    ],
  },
];

const PAD_BTN_NAMES = {
  0: "A",
  1: "B",
  2: "X",
  3: "Y",
  4: "LB",
  5: "RB",
  6: "LT",
  7: "RT",
  8: "Back",
  9: "Start",
  10: "L3",
  11: "R3",
  12: "DpadUp",
  13: "DpadDown",
  14: "DpadLeft",
  15: "DpadRight",
};
// Preferred first-button ordering only when two buttons land on the exact same frame.
const PAD_MOD_PREF = new Set(["LB", "RB", "LT", "RT", "L3", "R3", "Back", "Start"]);

let kbDeviceTab = "keyboard";
let capturingKeyAction = null;
let kbCapMod = null;
let kbCapSuppressUntil = 0;
let capturingPadAction = null;
let padCapIgnore = new Set();
let padCapFirstBtn = null;
let padCapPrevDown = new Set();

function startKeyCapture(act) {
  capturingPadAction = null;
  padCapFirstBtn = null;
  if (capturingKeyAction === act) {
    capturingKeyAction = null;
    kbCapMod = null;
  } else {
    capturingKeyAction = act;
    kbCapMod = null;
  }
  render();
}

async function commitKeyBind(act, val) {
  capturingKeyAction = null;
  kbCapMod = null;
  kbCapSuppressUntil = performance.now() + 200;
  try {
    S = await call("set_visf_keybind", { action: act, value: val });
    toast(`键鼠已绑定 ${act} → ${val}`, true);
  } catch { /* toast shown */ }
  render();
}

function domModName(e) {
  if (e.key === "Alt" || e.code === "AltLeft" || e.code === "AltRight") return "Alt";
  if (e.key === "Control" || e.code === "ControlLeft" || e.code === "ControlRight") return "Ctrl";
  if (e.key === "Shift" || e.code === "ShiftLeft" || e.code === "ShiftRight") return "Shift";
  return null;
}

function activeEventMod(e) {
  if (kbCapMod) return kbCapMod;
  if (e.altKey) return "Alt";
  if (e.ctrlKey) return "Ctrl";
  if (e.shiftKey) return "Shift";
  return null;
}

function domMouseButtonToVisf(btn) {
  if (btn === 0) return "LMB";
  if (btn === 1) return "MMB";
  if (btn === 2) return "RMB";
  if (btn === 3) return "Mouse4";
  if (btn === 4) return "Mouse5";
  return null;
}

function snapshotPadButtons() {
  const down = new Set();
  const pads = navigator.getGamepads ? navigator.getGamepads() : [];
  for (const p of pads) {
    if (!p) continue;
    for (const idxStr of Object.keys(PAD_BTN_NAMES)) {
      const i = Number(idxStr);
      const b = p.buttons[i];
      if (b && (b.pressed || ((i === 6 || i === 7) && b.value > 0.45))) {
        down.add(i);
      }
    }
  }
  return down;
}

function startPadCapture(act) {
  capturingKeyAction = null;
  if (capturingPadAction === act) {
    capturingPadAction = null;
    padCapFirstBtn = null;
    render();
    return;
  }
  capturingPadAction = act;
  padCapFirstBtn = null;
  padCapIgnore = snapshotPadButtons();
  padCapPrevDown = new Set(padCapIgnore);
  render();
}

function domCodeToVisfKey(e) {
  const c = e.code || "";
  if (/^Key[A-Z]$/.test(c)) return c.slice(3);
  if (/^Digit[0-9]$/.test(c)) return c.slice(5);
  if (/^F([1-9]|1[0-2])$/.test(c)) return c;
  if (/^Numpad[0-9]$/.test(c)) return c;
  const map = {
    Backspace: "Backspace",
    Tab: "Tab",
    Enter: "Enter",
    NumpadEnter: "Enter",
    Space: "Space",
    Insert: "Insert",
    Delete: "Delete",
    Home: "Home",
    End: "End",
    PageUp: "PageUp",
    PageDown: "PageDown",
    ArrowLeft: "Left",
    ArrowUp: "Up",
    ArrowRight: "Right",
    ArrowDown: "Down",
    NumpadDivide: "NumpadDiv",
    NumpadMultiply: "NumpadMul",
    NumpadAdd: "NumpadAdd",
    NumpadSubtract: "NumpadSub",
    NumpadDecimal: "NumpadDec",
    BracketLeft: "LeftBracket",
    BracketRight: "RightBracket",
    Equal: "Plus",
    Minus: "Minus",
    Semicolon: "Semicolon",
    Quote: "Quote",
    Comma: "Comma",
    Period: "Period",
    Slash: "Slash",
    Backslash: "Backslash",
    Backquote: "Tilde",
  };
  return map[c] || null;
}

let S = null;                 // status from the backend
let tab = "mods";
const TABS = ["mods", "install", "settings"];
let busy = false;

// Focus: every page has one or two zones; each zone is a list of items
// { el, act(), left(), right(), help, disabled }.
const nav = {
  mods: { zone: 0, idx: [0, 0] },
  install: { zone: 0, idx: [0] },
  settings: { zone: 0, idx: [0, 0] },
};
let zones = [[], []];

// ------------------------------------------------------------------ backend calls

async function call(cmd, args) {
  try {
    const r = await invoke(cmd, args || {});
    return r;
  } catch (e) {
    toast(String(e));
    throw e;
  }
}

async function refresh() {
  try { S = await invoke("get_status"); } catch (e) { toast(String(e)); return; }
  render();
}

// ------------------------------------------------------------------ helpers

function toast(text, info) {
  const t = $("toast");
  t.textContent = text;
  t.className = "toast" + (info ? " info" : "");
  t.hidden = false;
  clearTimeout(toast.timer);
  toast.timer = setTimeout(() => { t.hidden = true; }, 5200);
}

function banner(title, sub, fail) {
  const b = $("banner");
  $("banner-title").textContent = title;
  $("banner-title").className = "b-title" + (fail ? " fail" : "");
  $("banner-sub").textContent = sub || "";
  b.classList.remove("out");
  b.hidden = false;
  clearTimeout(banner.t1); clearTimeout(banner.t2);
  banner.t1 = setTimeout(() => b.classList.add("out"), 2600);
  banner.t2 = setTimeout(() => { b.hidden = true; }, 3100);
}

function confirmBox(title, text, yes, no) {
  return new Promise((resolve) => {
    $("modal-title").textContent = title;
    $("modal-text").textContent = text;
    $("modal-yes").textContent = yes || "确定";
    $("modal-no").textContent = no || "取消";
    $("modal").hidden = false;
    const done = (v) => { $("modal").hidden = true; $("modal-yes").onclick = $("modal-no").onclick = null; confirmBox.open = null; resolve(v); };
    $("modal-yes").onclick = () => done(true);
    $("modal-no").onclick = () => done(false);
    confirmBox.open = done;
  });
}

function needsPesterPatch() {
  return !!(
    S &&
    S.root &&
    S.installed &&
    switchOn("intimacy.enabled", false) &&
    S.pester_patch &&
    S.pester_patch.state !== "patched"
  );
}

function goToVisfTab() {
  const mods = modsWithSwitches();
  const idx = mods.findIndex((m) => m.id === "intimacy");
  if (idx >= 0) {
    nav.mods.idx[0] = idx;
    nav.mods.zone = 1;
  }
  tab = "mods";
  render();
  const sec = document.getElementById("pester-patch-section");
  if (sec) sec.scrollIntoView({ behavior: "smooth", block: "center" });
}

function renderPesterWarning(noticeEl, onVisfCard) {
  const txt = el(
    "span",
    "notice-text clickable",
    "Pester 与 Fappages 界面美术补丁尚未应用 —— 打补丁之前，Pester 只会显示占位的卡片和图标。"
  );
  txt.title = "点击跳转到 VISF → Pester 与 Fappages 界面美术补丁";
  txt.onclick = goToVisfTab;
  const actions = el("div", "notice-actions");
  if (!onVisfCard) {
    const goBtn = el("button", null, "打开 VISF");
    goBtn.disabled = busy;
    goBtn.onclick = goToVisfTab;
    actions.append(goBtn);
  }
  const applyBtn = el("button", "primary", busy ? "正在打补丁…" : "立即应用");
  applyBtn.disabled = busy || S.running || (S.pester_patch && S.pester_patch.state === "unknown");
  applyBtn.onclick = () => applyPesterPatch(true);
  actions.append(applyBtn);
  noticeEl.append(txt, actions);
  noticeEl.hidden = false;
}

function modsWithSwitches() { return S ? S.catalog.mods : []; }

function switchOn(key, defaultOn) {
  if (!S) return !!defaultOn;
  if (Object.prototype.hasOwnProperty.call(S.switches, key)) return !!S.switches[key];
  return !!defaultOn;
}

function labelOf(key) {
  for (const m of modsWithSwitches()) for (const s of m.switches) if (s.key === key) return s.label;
  return key;
}

function modValue(m) {
  if (m.always_on) return S.installed ? { text: "已包含", on: true } : { text: "未安装", on: false };
  const n = m.switches.filter((s) => switchOn(s.key, s.default_on)).length;
  if (n === 0) return { text: "关", on: false };
  if (n === m.switches.length) return { text: "开", on: true };
  return { text: `已开启 ${n}/${m.switches.length}`, on: true };
}

// ------------------------------------------------------------------ render

function render() {
  if (!S) return;
  document.querySelectorAll(".tabs button").forEach((b) => b.classList.toggle("active", b.dataset.tab === tab));
  document.querySelectorAll(".page").forEach((p) => p.classList.toggle("active", p.id === "page-" + tab));
  renderChip();
  if (tab === "mods") renderMods();
  if (tab === "install") renderInstall();
  if (tab === "settings") renderSettings();
  renderPlay();
  applyFocus();
}

function renderChip() {
  const c = $("chip");
  c.replaceChildren();
  if (!S.root) { c.className = "chip bad"; c.append("未选择启动器文件夹"); return; }
  const fam = S.launcher && S.launcher.family && S.launcher.family !== "Other" ? S.launcher.family + " · " : "";
  if (S.legacy_compiled_exe) { c.className = "chip warn"; c.append(fam, "需要原版 ", el("b", null, "larp.exe")); return; }
  const modeTag = S.install_mode === "universal" ? "（通用版）" : "";
  if (S.installed && S.up_to_date) { c.className = "chip ok"; c.append(fam, "模组支持 ", el("b", null, "v" + S.installed + modeTag)); return; }
  if (S.installed) { c.className = "chip warn"; c.append(fam, "可更新 ", el("b", null, "v" + S.catalog.version)); return; }
  c.className = "chip bad"; c.append(fam, "模组支持未安装");
}

function renderPlay() {
  const p = $("btn-play");
  p.classList.toggle("running", !!S.running);
  const isVodkaGui = S.launcher && S.launcher.family === "VODKA" && S.start && S.start.toLowerCase() === "vodka-launcher.exe";
  p.firstElementChild.textContent = S.running ? "运行中" : (isVodkaGui ? "打开 VODKA" : "启动游戏");
  p.disabled = !S.root || !S.start || S.running || busy;
}

function renderMods() {
  const notice = $("mods-notice");
  notice.replaceChildren();
  notice.hidden = true;
  const goInstall = (label) => { const b = el("button", null, label); b.onclick = () => setTab("install"); return b; };
  if (!S.root) {
    notice.append(el("span", null, "首先，请告诉管理器你的启动器在哪里。"), goInstall("去设置"));
    notice.hidden = false;
  } else if (S.legacy_compiled_exe) {
    const fixBtn = el("button", null, "安装原版 LARP");
    fixBtn.onclick = () => installStockLarp();
    notice.append(
      el("span", null, "你的 bin\\larp.exe 内置了旧版编译进去的模组，会阻止新的通用模组（如自定义电台）加载。请换成原版 larp.exe（会保留模组、自定义电台和存档）："),
      fixBtn
    );
    notice.hidden = false;
  } else if (!S.installed) {
    notice.append(el("span", null, "模组支持尚未安装，因此这些开关在游戏内不会生效。"), goInstall("安装"));
    notice.hidden = false;
  } else if (S.manager_update_available && S.catalog.manager) {
    const u = el("button", null, `将管理器更新到 v${S.catalog.manager.version}`);
    u.onclick = updateManager;
    notice.append(el("span", null, `BBC Mod Manager v${S.catalog.manager.version} 已发布。`), u);
    notice.hidden = false;
  } else if (S.installed && !S.up_to_date && !S.running && (!S.launcher || S.launcher.ok)) {
    const u = el("button", null, `将模组更新到 v${S.catalog.version}`);
    u.onclick = install;
    notice.append(
      el("span", null, `你已安装的模组文件已过期（缺少较新的模组/修复）。请更新到 v${S.catalog.version}：`),
      u
    );
    notice.hidden = false;
  } else if (S.running) {
    notice.append(el("span", null, "游戏正在运行。请在暂停菜单 › 模组设置 中更改模组，或关闭游戏后在此更改。"));
    notice.hidden = false;
  } else if (needsPesterPatch()) {
    const curMod = modsWithSwitches()[Math.min(nav.mods.idx[0], Math.max(0, modsWithSwitches().length - 1))];
    renderPesterWarning(notice, !!(curMod && curMod.id === "intimacy"));
  }

  const mods = modsWithSwitches();
  const n = nav.mods;
  n.idx[0] = Math.min(n.idx[0], mods.length - 1);
  const list = $("modlist");
  list.replaceChildren();
  zones = [[], []];
  mods.forEach((m, i) => {
    const r = el("div", "row" + (i === n.idx[0] ? " selected" : ""));
    r.append(el("span", "name", m.name));
    if (m.tag) r.append(el("span", "tag", m.tag));
    const v = modValue(m);
    r.append(el("span", "val" + (v.on ? " on" : ""), v.text));
    r.onclick = () => { n.zone = 0; n.idx[0] = i; n.idx[1] = 0; render(); };
    list.append(r);
    zones[0].push({
      el: r,
      help: m.description,
      act: () => { if (mods[i].switches.length) { n.zone = 1; n.idx[1] = 0; render(); } },
      right: () => { if (mods[i].switches.length) { n.zone = 1; n.idx[1] = 0; render(); } },
      select: () => { n.idx[0] = i; n.idx[1] = 0; render(); },
    });
  });

  const m = mods[n.idx[0]];
  const d = $("moddetail");
  d.replaceChildren();
  if (!m) return;
  const hero = el("div", "hero" + (m.always_on ? " menu" : ""));
  hero.append(el("h1", null, m.name), el("div", "meta", `v${m.version}  ·  ${m.tag || "模组"}`));
  d.append(hero, el("div", "desc", m.description));
  if (m.always_on) {
    d.append(el("div", "included", S.installed
      ? "随模组支持一同提供。在游戏内按 ESC：你会在“设置”下方找到它。"
      : "随模组支持一同提供：请在“安装”标签页中安装。"));
    return;
  }
  d.append(el("div", "section-title", "开关"));
  const box = el("div", "switches changer");
  m.switches.forEach((s, j) => {
    const needsOff = s.needs && !switchOn(s.needs);
    const locked = S.running || !S.root;
    const r = el("div", "row" + (needsOff ? " disabled" : ""));
    r.append(el("span", "name", s.label));
    if (needsOff) r.append(el("span", "needs", "需要 " + labelOf(s.needs)));
    const on = switchOn(s.key, s.default_on);
    r.append(el("span", "val" + (on ? " on" : ""), on ? "开" : "关"));
    const toggle = async (want) => {
      if (needsOff || locked) {
        if (S.running) toast("请先关闭游戏，或使用暂停菜单 › 模组设置。");
        else if (!S.root) toast("请先选择你的启动器文件夹（安装标签页）。");
        else toast(`请先开启${labelOf(s.needs)}。`);
        return;
      }
      const to = want === undefined ? !on : want;
      if (to === on) return;
      S = await call("set_switch", { key: s.key, on: to });
      render();
      if (s.key === "intimacy.enabled" && to === true && needsPesterPatch()) {
        const applyNow = await confirmBox(
          "应用 Pester 与 Fappages 界面美术补丁？",
          "VISF 现已开启，但 Pester 与 Fappages 界面美术补丁尚未应用。若不应用，Pester 只会显示原版的占位卡片和图标，而不是 50 张 AI 头像与自定义的 Pester/Fappages 手机图标。\n\n现在应用吗（约 0.5 秒，会自动备份 ttdb_ui.ttpf.bbc-orig）？",
          "立即应用",
          "稍后"
        );
        if (applyNow) await applyPesterPatch(true);
      }
    };
    r.onclick = () => { n.zone = 1; n.idx[1] = j; toggle(); };
    box.append(r);
    zones[1].push({ el: r, help: s.help, act: () => toggle(), left: () => toggle(false), right: () => toggle(true), disabled: needsOff });
  });
  d.append(box);
  if (m.id === "custom-radio") {
    d.append(el("div", "section-title", "电台编辑器"));
    const actions = el("div", "actions-row");
    const editBtn = el("button", "btn primary", "编辑电台");
    editBtn.disabled = !S.root;
    const openEditor = async () => {
      if (!S.root) { toast("请先选择你的启动器文件夹（安装标签页）。"); return; }
      try {
        await call("open_radio_editor");
        toast("已打开自定义电台编辑器。", true);
      } catch { /* toast shown */ }
    };
    editBtn.onclick = openEditor;
    actions.append(editBtn);
    zones[1].push({
      el: editBtn,
      help: "打开 Edit-Radio-Stations.cmd，可添加 YouTube 播放列表、本地音乐文件夹，并查看免费 Spotify 的设置方法（无需手动编辑文本）。",
      act: openEditor,
      disabled: !S.root,
    });
    const dirBtn = el("button", "btn", "打开 custom-radios 文件夹");
    dirBtn.disabled = !S.root;
    const openDir = async () => {
      if (!S.root) { toast("请先选择你的启动器文件夹（安装标签页）。"); return; }
      await call("open_radio_folder");
    };
    dirBtn.onclick = openDir;
    actions.append(dirBtn);
    zones[1].push({
      el: dirBtn,
      help: "在资源管理器中打开你的 custom-radios 文件夹，可放入 MP3/WAV/FLAC 歌曲或编辑 stations.ini。",
      act: openDir,
      disabled: !S.root,
    });
    d.append(actions);
  }
  if (m.id === "vi-body") {
    d.append(el("div", "section-title", "CBBE / HIMBO / BodySlide 预设安装器"));
    const actions = el("div", "actions-row");
    const instBtn = el("button", "btn primary", "打开预设安装器");
    instBtn.disabled = !S.root;
    const openInstaller = async () => {
      if (!S.root) { toast("请先选择你的启动器文件夹（安装标签页）。"); return; }
      try {
        await call("open_body_preset_installer");
        toast("已打开 VI Body 预设安装器。", true);
      } catch { /* toast shown */ }
    };
    instBtn.onclick = openInstaller;
    actions.append(instBtn);
    zones[1].push({
      el: instBtn,
      help: "打开 VI-Body-Preset-Installer.exe，可拖放 Skyrim CBBE / 3BA / BHUNP / UNP / HIMBO / OBody 的 .xml 或 .zip 预设（追加到已安装预设库中，不会覆盖）。",
      act: openInstaller,
      disabled: !S.root,
    });
    const dirBtn = el("button", "btn", "打开预设文件夹");
    dirBtn.disabled = !S.root;
    const openDir = async () => {
      if (!S.root) { toast("请先选择你的启动器文件夹（安装标签页）。"); return; }
      await call("open_body_presets_folder");
    };
    dirBtn.onclick = openDir;
    actions.append(dirBtn);
    zones[1].push({
      el: dirBtn,
      help: "在资源管理器中打开 mods/body_studio/presets。",
      act: openDir,
      disabled: !S.root,
    });
    d.append(actions);
  }
  if (m.id === "intimacy") {
    const warn = el("div", "patch-card warn");
    warn.append(el(
      "div",
      "patch-status",
      "开发中兼容性提示：与 VISF 同时启用其它模组可能引发错误或冲突。如果遇到问题，请在使用 VISF 时禁用其它模组。未来更新还会加入更多角色和选项。"
    ));
    warn.append(el(
      "div",
      "patch-path",
      "Mandy 身体与 Pester 界面美术：VISF 会在运行时自动为 Mandy 换上肤色匹配的阴道与乳头 —— 点击下方的一键补丁，可获得 Pester 的 50 张 AI 头像 + 自定义 Pester/Fappages 手机图标，以及 Mandy 配套的胸部乳晕。"
    ));
    d.append(warn);

    const pp = S.pester_patch || { state: "not_set", game_dir: null, ttpf_path: null, backup: false, detail: "" };
    const pTitle = el("div", "section-title", "Pester 与 Fappages 界面美术补丁");
    pTitle.id = "pester-patch-section";
    d.append(pTitle);
    const pCard = el("div", "patch-card " + (pp.state === "patched" ? "ok" : pp.state === "stock" ? "warn" : pp.state === "unknown" ? "bad" : ""));
    const pStatusText = pp.state === "patched"
      ? "已打补丁 —— 已安装 50 张 Pester AI 头像 + 自定义 Pester（火焰）与 Fappages（\"FP\"）手机图标。"
      : pp.state === "stock"
        ? "未打补丁 —— 原版游戏只有占位的图标/卡片。请点击下方的应用按钮（约 0.5 秒，会自动备份原始文件）。"
        : pp.detail || "请选择你的 Xbox 版游戏文件夹，以便为 Pester 头像和自定义手机应用图标打补丁。";
    pCard.append(el("div", "patch-status", pStatusText));
    if (pp.game_dir) {
      pCard.append(el("div", "patch-path", pp.game_dir));
    }
    d.append(pCard);

    const pActions = el("div", "actions-row");
    if (pp.state !== "patched") {
      const pApplyBtn = el("button", "btn primary", busy ? "正在打补丁…" : "应用 Pester 与 Fappages 界面补丁");
      pApplyBtn.disabled = busy || S.running || pp.state === "unknown";
      pApplyBtn.onclick = () => applyPesterPatch(false);
      pActions.append(pApplyBtn);
      zones[1].push({
        el: pApplyBtn,
        help: "备份 data\\ttdb\\ui\\ttdb_ui.ttpf（.bbc-orig），并仅修补 52 个未使用的槽位，写入 50 张 Pester AI 头像 + 自定义 Pester 与 Fappages 手机图标。",
        act: () => applyPesterPatch(false),
        disabled: pApplyBtn.disabled,
      });
    } else if (pp.backup) {
      const pRestBtn = el("button", "btn", busy ? "正在还原…" : "还原原始 UI 归档");
      pRestBtn.disabled = busy || S.running;
      pRestBtn.onclick = restorePesterPatch;
      pActions.append(pRestBtn);
      zones[1].push({
        el: pRestBtn,
        help: "从 ttdb_ui.ttpf.bbc-orig 还原未经修改的原版 ttdb_ui.ttpf。",
        act: restorePesterPatch,
        disabled: pRestBtn.disabled,
      });
    }
    d.append(pActions);
  }
  if (m.id === "undress-wardrobe" || m.id === "intimacy" || m.id === "vi-body") {
    const mp = S.mandy_patch || { state: "not_set", game_dir: null, ttpf_path: null, backup: false, detail: "" };
    d.append(el("div", "section-title", "Mandy 皮肤与乳晕贴图补丁"));
    const card = el("div", "patch-card " + (mp.state === "patched" ? "ok" : mp.state === "stock" ? "warn" : mp.state === "unknown" ? "bad" : ""));
    const statusText = mp.state === "patched"
      ? "已打补丁 —— Mandy 的胸部皮肤已换上肤色匹配的玫瑰棕色乳晕。"
      : mp.state === "stock"
        ? "未打补丁 —— 原版游戏中 Mandy 没有绘制乳晕。请点击下方的应用按钮（会自动备份原始文件）。"
        : mp.detail || "请选择你的 Xbox 版游戏文件夹，以便为 Mandy 的胸部贴图打补丁。";
    card.append(el("div", "patch-status", statusText));
    if (mp.game_dir) {
      card.append(el("div", "patch-path", mp.game_dir));
    }
    d.append(card);

    const actions = el("div", "actions-row");
    if (mp.state !== "patched") {
      const applyBtn = el("button", "btn primary", busy ? "正在打补丁…" : "应用 Mandy 乳晕补丁");
      applyBtn.disabled = busy || S.running || mp.state === "unknown";
      applyBtn.onclick = applyMandyPatch;
      actions.append(applyBtn);
      zones[1].push({
        el: applyBtn,
        help: "备份 data\\ttdb\\peds\\ttdb_peds_1_3.ttpf（.bbc-orig），并仅修补 Mandy 的胸部漫反射贴图（#988），换上玫瑰棕色乳晕。",
        act: applyMandyPatch,
        disabled: applyBtn.disabled,
      });
    } else if (mp.backup) {
      const restBtn = el("button", "btn", busy ? "正在还原…" : "还原原始贴图");
      restBtn.disabled = busy || S.running;
      restBtn.onclick = restoreMandyPatch;
      actions.append(restBtn);
      zones[1].push({
        el: restBtn,
        help: "从 ttdb_peds_1_3.ttpf.bbc-orig 还原未经修改的原版 ttdb_peds_1_3.ttpf。",
        act: restoreMandyPatch,
        disabled: restBtn.disabled,
      });
    }
    const dirBtn = el("button", "btn", mp.game_dir ? "更改 Xbox 版游戏文件夹" : "选择 Xbox 版游戏文件夹");
    dirBtn.disabled = busy || S.running;
    dirBtn.onclick = pickGameDir;
    actions.append(dirBtn);
    zones[1].push({
      el: dirBtn,
      help: "选择你的 Xbox 版游戏文件夹（即包含 data\\ttdb\\peds\\ttdb_peds_1_3.ttpf 的文件夹）。",
      act: pickGameDir,
      disabled: dirBtn.disabled,
    });
    d.append(actions);
  }
  if (m.id === "intimacy") {
    const kb = S.visf_keybinds || {
      preset: "default",
      pad_preset: "standard",
      controller_swap_modifiers: false,
      keys: {},
      pad: {},
      ini_path: null,
    };
    d.append(el("div", "section-title", "VISF 控制与按键绑定（实时热重载）"));
    const kbCard = el("div", "patch-card");

    const devRow = el("div", "launcher-switch");
    [
      ["keyboard", "键盘 + 鼠标"],
      ["controller", "手柄（Xbox / PlayStation）"],
    ].forEach(([did, dlbl]) => {
      const db = el("button", "pill-btn" + (kbDeviceTab === did ? " active" : ""), dlbl);
      db.onclick = () => {
        kbDeviceTab = did;
        capturingKeyAction = null;
        kbCapMod = null;
        capturingPadAction = null;
        padCapFirstBtn = null;
        render();
      };
      devRow.append(db);
    });
    kbCard.append(devRow);

    const isPromptCapture = capturingKeyAction === "spend_time" || capturingKeyAction === "send_home";
    const promptKeyList = (kb.prompt_keys && kb.prompt_keys.length)
      ? kb.prompt_keys.join(", ")
      : "F, Space, Shift, R, Tab, Q, RMB, LMB, Ctrl, C, E, Up, Down, Left, V";
    kbCard.append(el(
      "div",
      "patch-status",
      capturingKeyAction
        ? (isPromptCapture
            ? `原生提示键帽绑定 —— 按下或组合 bindings.ini 中的按键（${promptKeyList}）（Esc 取消）…`
            : "按下一个按键、按住 Alt/Ctrl/Shift + 按键、点击 RMB/MMB/Mouse4/Mouse5，或使用滚轮（Esc 取消）…")
        : capturingPadAction
          ? "轻按任意按钮即为单键绑定，或按住一个按钮再按第二个组成组合键（Esc 取消）…"
          : kbDeviceTab === "controller"
            ? "选择手柄预设，或点击下方任一绑定 —— 轻按一个按钮（如 Y），或按住一个再按另一个组成组合键（如 LB+Y、LT+X、L3+Y）。会保存到 intimacy-keys.ini 并在游戏内实时生效。"
            : "选择键鼠预设，或点击下方任一绑定 —— 轻按一个按键、按住 Ctrl/Shift/Alt + 按键组成组合键（如 Ctrl+E、Ctrl+R）、点击 Mouse4/Mouse5/MMB/RMB，或使用滚轮。「共度时光」和「送回家」使用原生 bindings.ini 键帽图标。"
    ));
    if (kb.ini_path) {
      kbCard.append(el("div", "patch-path", kb.ini_path));
    }

    if (kbDeviceTab === "keyboard") {
      const presetRow = el("div", "launcher-switch");
      [
        ["default", "默认（全键盘）"],
        ["tkl", "TKL / 60%（无小键盘）"],
        ["vodka_safe", "VODKA 安全（无 F7/F10）"],
        ["vodka_tkl", "VODKA + TKL"],
      ].forEach(([pid, plbl]) => {
        const pb = el("button", "pill-btn" + (kb.preset === pid ? " active" : ""), plbl);
        pb.disabled = !S.root || busy;
        pb.onclick = async () => {
          capturingKeyAction = null;
          kbCapMod = null;
          capturingPadAction = null;
          try { S = await call("apply_visf_keybind_preset", { preset: pid }); toast(`已应用${plbl}按键绑定。`, true); } catch { return; }
          render();
        };
        presetRow.append(pb);
      });
      kbCard.append(presetRow);

      VISF_KEYBIND_GROUPS.forEach((grp) => {
        kbCard.append(el("div", "det-label", grp.title));
        const grid = el("div", "kb-grid");
        grp.items.forEach(([act, lbl]) => {
          const row = el("div", "kb-row");
          row.append(el("span", "kb-lbl", lbl));
          const isCap = capturingKeyAction === act;
          const curVal = (kb.keys && kb.keys[act]) || "None";
          const isPromptDefault = (act === "spend_time" || act === "send_home") && curVal === "None";
          const capText = kbCapMod ? `${kbCapMod}+…（或松开）` : "按下按键 / 鼠标…";
          const displayVal = isCap ? capText : (isPromptDefault ? "游戏提示按键" : (curVal === "None" ? "无" : curVal));
          const kbtn = el("button", "kb-btn" + (isCap ? " capturing" : ""), displayVal);
          kbtn.disabled = !S.root || busy;
          kbtn.onclick = () => startKeyCapture(act);
          const clr = el("button", "kb-clear", "×");
          clr.title = isPromptDefault ? "已在使用游戏提示按键" : "重置为无 / 游戏提示按键";
          clr.disabled = !S.root || busy || curVal === "None";
          clr.onclick = async () => {
            capturingKeyAction = null;
            kbCapMod = null;
            try { S = await call("set_visf_keybind", { action: act, value: "None" }); } catch { return; }
            render();
          };
          row.append(kbtn, clr);
          grid.append(row);
        });
        kbCard.append(grid);
      });
    } else {
      const padPresetRow = el("div", "launcher-switch");
      [
        [false, "standard", "标准（LB 动作 / RB 移动）"],
        [true, "swapped", "互换（RB 动作 / LB 移动）"],
      ].forEach(([swapVal, pid, plbl]) => {
        const pb = el("button", "pill-btn" + (kb.pad_preset === pid ? " active" : ""), plbl);
        pb.disabled = !S.root || busy;
        pb.onclick = async () => {
          capturingKeyAction = null;
          kbCapMod = null;
          capturingPadAction = null;
          padCapFirstBtn = null;
          try { S = await call("set_visf_controller_swap", { swap: swapVal }); toast(`已应用${plbl}手柄绑定。`, true); } catch { return; }
          render();
        };
        padPresetRow.append(pb);
      });
      kbCard.append(padPresetRow);

      VISF_PADBIND_GROUPS.forEach((grp) => {
        kbCard.append(el("div", "det-label", grp.title));
        const grid = el("div", "kb-grid");
        grp.items.forEach(([act, lbl]) => {
          const row = el("div", "kb-row");
          row.append(el("span", "kb-lbl", lbl));
          const isCap = capturingPadAction === act;
          const curVal = (kb.pad && kb.pad[act]) || "None";
          const isPromptDefault = (act === "pad_spend_time" || act === "pad_send_home") && curVal === "None";
          const capText = padCapFirstBtn ? `${padCapFirstBtn}+…（或松开）` : "按下按钮…";
          const displayVal = isCap ? capText : (isPromptDefault ? "游戏提示按键" : (curVal === "None" ? "无" : curVal));
          const pbtn = el("button", "kb-btn" + (isCap ? " capturing" : ""), displayVal);
          pbtn.disabled = !S.root || busy;
          pbtn.onclick = () => startPadCapture(act);
          const clr = el("button", "kb-clear", "×");
          clr.title = isPromptDefault ? "已在使用游戏提示按键" : "重置为无 / 游戏提示按键";
          clr.disabled = !S.root || busy || curVal === "None";
          clr.onclick = async () => {
            capturingPadAction = null;
            padCapFirstBtn = null;
            try { S = await call("set_visf_padbind", { action: act, value: "None" }); } catch { return; }
            render();
          };
          row.append(pbtn, clr);
          grid.append(row);
        });
        kbCard.append(grid);
      });
    }
    d.append(kbCard);
  }
}

function renderInstall() {
  const n = nav.install;
  zones = [[], []];
  const iNotice = $("install-notice");
  if (iNotice) {
    iNotice.replaceChildren();
    iNotice.hidden = true;
    if (needsPesterPatch() && !S.running) {
      renderPesterWarning(iNotice, false);
    }
  }
  // Step 1
  const detected = Array.isArray(S.detected_launchers) ? S.detected_launchers : [];
  const larpDet = detected.find((d) => d.family === "LARP");
  const vodkaDet = detected.find((d) => d.family === "VODKA");
  const activeFam = S.launcher && S.launcher.family ? S.launcher.family : "";
  const bLarp = $("btn-use-larp");
  const bVodka = $("btn-use-vodka");
  bLarp.classList.toggle("active", activeFam === "LARP");
  bVodka.classList.toggle("active", activeFam === "VODKA");
  bLarp.textContent = larpDet ? `LARP（${larpDet.folder_name}）` : "LARP（浏览…）";
  bVodka.textContent = vodkaDet ? `VODKA（${vodkaDet.folder_name}）` : "VODKA（浏览…）";
  bLarp.disabled = busy || S.running;
  bVodka.disabled = busy || S.running;
  bLarp.onclick = () => (larpDet ? selectLauncher(larpDet.path) : pickFolder());
  bVodka.onclick = () => (vodkaDet ? selectLauncher(vodkaDet.path) : pickFolder());

  const detBox = $("launcher-detected");
  detBox.replaceChildren();
  if (detected.length > 1) {
    detBox.hidden = false;
    detBox.append(el("span", "det-label", "已检测到："));
    detected.forEach((d) => {
      const cb = el("button", "det-chip" + (d.active ? " active" : ""), `${d.label} · ${d.folder_name}`);
      cb.title = d.path;
      cb.disabled = busy || S.running || d.active;
      cb.onclick = () => selectLauncher(d.path);
      detBox.append(cb);
    });
  } else {
    detBox.hidden = true;
  }

  $("root-path").textContent = S.root || "尚未选择";
  $("step1").classList.toggle("done", !!S.root);
  $("btn-pick").textContent = S.root ? "更改" : "浏览";
  const ls = $("larp-state");
  const ubtn = $("btn-update-larp");
  if (S.larp_update) {
    ls.hidden = false;
    if (S.legacy_compiled_exe) {
      ls.textContent = `检测到内置了旧版模组的 larp.exe —— 请点击“安装原版 LARP”（v${S.larp_update.latest}），以便通用模组（如自定义电台）正常加载（会保留模组、自定义电台和存档）。`;
      ls.className = "state warn";
      ubtn.hidden = false;
      ubtn.textContent = `安装原版 v${S.larp_update.latest}`;
      ubtn.disabled = busy || S.running || !S.larp_update.asset_name;
    } else if (S.larp_update.available) {
      ls.textContent = `已安装 LARP v${S.larp_update.current} —— 新版本 v${S.larp_update.latest} 已发布（更新 LARP 的同时会保留你的模组、自定义电台和存档）。`;
      ls.className = "state warn";
      ubtn.hidden = false;
      ubtn.textContent = `更新到 v${S.larp_update.latest}`;
      ubtn.disabled = busy || S.running || !S.larp_update.asset_name;
    } else {
      ls.textContent = `LARP v${S.larp_update.current} —— 已与 larpcity/larp 保持最新。`;
      ls.className = "state ok";
      ubtn.hidden = true;
    }
  } else if (S.launcher && S.launcher.family === "VODKA") {
    ls.hidden = false;
    const vv = S.launcher.version ? ` v${S.launcher.version}` : "";
    ls.textContent = `已检测到 VODKA${vv} —— 请使用 VODKA Launcher 来更新和启动 VODKA（你的 BBC 模组会自动保持完好）。`;
    ls.className = "state ok";
    ubtn.hidden = true;
  } else {
    ls.hidden = true;
    ubtn.hidden = true;
  }
  // Step 2
  const st = $("install-state");
  let btn = "安装";
  const blocked = S.launcher && !S.launcher.ok;
  const isVodka = S.launcher && S.launcher.family === "VODKA";
  const modeLabel = S.install_mode === "universal"
    ? (isVodka ? "（通用 DLL —— 不受 VODKA 更新影响）" : "（通用 DLL —— 不受 LARP 更新影响）")
    : "";
  if (!S.root) { st.textContent = "请先选择你的启动器文件夹。"; st.className = "state"; }
  else if (blocked && !S.installed) { st.textContent = S.launcher.message; st.className = "state bad"; }
  else if (S.legacy_compiled_exe) { st.textContent = "内置旧版模组的 larp.exe 仍在 bin\\ 中 —— 请点击安装/更新（会还原备份），或在步骤 1 中安装原版 LARP，以便自定义电台正常加载。"; st.className = "state warn"; btn = "更新"; }
  else if (S.installed && S.up_to_date) { st.textContent = `已安装：v${S.installed}${modeLabel}。一切就绪。`; st.className = "state ok"; btn = "重新安装"; }
  else if (S.installed === "mismatch") { st.textContent = "已安装的模组 exe 与此 LARP 版本不匹配。请更新，或安装通用模组支持。"; st.className = "state warn"; btn = "更新"; }
  else if (S.installed === "outdated" || S.installed === "custom") { st.textContent = `已安装的模组文件已过期${modeLabel}。请更新到 v${S.catalog.version} 以获取全部最新模组和修复。`; st.className = "state warn"; btn = "更新"; }
  else if (S.installed) { st.textContent = `已安装 v${S.installed}${modeLabel}。新版本 v${S.catalog.version} 已发布。`; st.className = "state warn"; btn = "更新"; }
  else if (S.backup) { st.textContent = "未安装：当前的启动器 exe 是原版（或被启动器更新替换过）。"; st.className = "state warn"; }
  else { st.textContent = "未安装。"; st.className = "state"; }
  $("step2").classList.toggle("done", !!S.installed && !!S.up_to_date);
  $("btn-install").textContent = btn;
  $("btn-install").disabled = !S.root || busy || S.running || blocked;
  // Local .zip manual install link is shown once a valid folder is picked (works offline / custom builds).
  $("btn-zip").hidden = !S.root;
  $("btn-zip").disabled = !S.root || busy || S.running;
  const found = S.launcher && S.launcher.ok ? S.launcher.message + " " : "";
  $("btn-getlarp").hidden = !blocked;
  const baseDesc = !S.root
    ? "自动从 github.com/fxceless/bbc-mods 下载并安装模组支持。"
    : blocked
      ? ""
      : S.launcher && S.launcher.universal
        ? (isVodka
            ? "不会改动 vodka.exe，因此后续 VODKA 更新后模组依然可用。"
            : "不会改动 bin\\larp.exe，因此后续 LARP 更新后模组依然可用。")
        : "原始文件会先备份到 bbc-backup，因此你随时可以还原。";
  $("install-hint").textContent = `${found}${baseDesc}`.trim();
  // Step 3/4
  $("step3").classList.toggle("done", !!S.installed && Object.values(S.switches).some(Boolean));
  $("btn-restore").disabled = !S.backup || busy || S.running;

  const steps = [
    { el: $("step1"), btn: ubtn.hidden ? $("btn-pick") : ubtn, help: ubtn.hidden ? "告诉管理器你运行游戏所用的 LARP 或 VODKA 文件夹。" : "直接从 larpcity/larp 更新 LARP，同时保留模组、launch.ps1/series-x.cmd/options.ini 设置、自定义电台、存档和着色器缓存。" },
    { el: $("step2"), btn: $("btn-install"), help: blockedHelp() || "将模组支持安装到你的 LARP 或 VODKA 文件夹。通用模式可在 LARP 和 VODKA 更新后继续工作，且不会改动 larp.exe 或 vodka.exe。" },
    { el: $("step3"), btn: $("btn-gomods"), help: "选择要启用哪些模组。" },
    { el: $("step4"), btn: $("btn-restore"), help: "移除模组 DLL，或还原备份的原始启动器文件。" },
  ];
  steps.forEach((s, i) => {
    s.el.onmouseenter = () => { n.idx[0] = i; applyFocus(); };
    zones[0].push({ el: s.el, help: s.help, act: () => s.btn.click(), disabled: s.btn.disabled });
  });
}

function blockedHelp() {
  return S.launcher && !S.launcher.ok ? S.launcher.message : "";
}

const SETTINGS_ROWS = [
  { name: "启动游戏使用", help: "“启动游戏”按钮使用哪个启动文件（或 VODKA Launcher）。" },
  { name: "启动器文件夹", help: "你运行游戏所用的 LARP 或 VODKA 文件夹。模组选择保存在其中的 mods.ini 里。" },
  { name: "更新", help: "检查更新的模组包，以及 github.com/larpcity/larp 上更新的 LARP 上游版本。" },
  { name: "关于", help: "本程序会做什么、不会做什么。" },
];

function renderSettings() {
  const n = nav.settings;
  zones = [[], []];
  const list = $("settings-list");
  list.replaceChildren();
  SETTINGS_ROWS.forEach((row, i) => {
    const r = el("div", "row" + (i === n.idx[0] ? " selected" : ""));
    r.append(el("span", "name", row.name));
    r.onclick = () => { n.zone = 0; n.idx[0] = i; n.idx[1] = 0; render(); };
    list.append(r);
    const enter = () => { if (zones[1].length) { n.zone = 1; n.idx[1] = 0; render(); } };
    zones[0].push({ el: r, help: row.help, act: enter, right: enter, select: () => { n.idx[0] = i; n.idx[1] = 0; render(); } });
  });

  const d = $("settings-detail");
  d.replaceChildren();
  const hero = el("div", "hero menu");
  hero.append(el("h1", null, SETTINGS_ROWS[n.idx[0]].name));
  d.append(hero);
  const addButton = (box, label, fn, help, disabled) => {
    const b = el("button", "btn", label);
    b.disabled = !!disabled;
    b.onclick = fn;
    box.append(b);
    zones[1].push({ el: b, act: fn, help, disabled });
  };

  if (n.idx[0] === 0) {
    if (!S.root) { d.append(el("div", "desc", "请先选择你的启动器文件夹（安装标签页）。")); return; }
    if (!S.scripts.length) { d.append(el("div", "desc", "在你的启动器文件夹中没有找到启动文件（.cmd、.bat 或 vodka-launcher.exe）。")); return; }
    d.append(el("div", "section-title", "找到的启动文件"));
    const box = el("div", "switches");
    S.scripts.forEach((name) => {
      const r = el("div", "row");
      r.append(el("span", "name", name));
      const used = name === S.start;
      r.append(el("span", "val" + (used ? " on" : ""), used ? "使用中" : ""));
      const pick = async () => { S = await call("set_start", { name }); render(); };
      r.onclick = pick;
      box.append(r);
      zones[1].push({ el: r, act: pick, help: `“启动游戏”会运行 ${name}。` });
    });
    d.append(box);
  } else if (n.idx[0] === 1) {
    const kv = el("div", "kv"); kv.append(el("b", null, "文件夹"), el("code", null, S.root || "尚未选择"));
    const kv2 = el("div", "kv"); kv2.append(el("b", null, "模组选择文件"), el("code", null, S.ini || "-"));
    const kv3 = el("div", "kv"); kv3.append(el("b", null, "启动器程序"), el("code", null, S.exe_name || "-"));
    d.append(kv, kv3, kv2);
    const box = el("div", "actions-row");
    addButton(box, "打开文件夹", () => call("open_folder"), "在资源管理器中打开启动器文件夹。", !S.root);
    addButton(box, S.root ? "更改" : "浏览", pickFolder, "选择另一个启动器文件夹。");
    d.append(box);
  } else if (n.idx[0] === 2) {
    const kv = el("div", "kv"); kv.append(el("b", null, "模组列表"), el("span", null, S.catalog_source === "online" ? "在线：最新发布（fxceless/bbc-mods）" : "内置（尚未在线检查）"));
    const kv2 = el("div", "kv"); kv2.append(el("b", null, "最新模组包"), el("span", null, "v" + S.catalog.version + (S.catalog.universal ? "（通用 DLL）" : S.catalog.package ? "" : "（暂无可下载文件）")));
    const instText = !S.installed
      ? "否"
      : (S.installed === "outdated" || S.installed === "custom")
        ? `已过期（${S.install_mode || "universal"}）→ 可更新到 v${S.catalog.version}`
        : `v${S.installed}（${S.install_mode || "legacy"}）`;
    const kv3 = el("div", "kv"); kv3.append(el("b", null, "已安装模组"), el("span", null, instText));
    const isVodkaUpd = S.launcher && S.launcher.family === "VODKA";
    const kv4 = el("div", "kv");
    if (isVodkaUpd) {
      const vv = S.launcher.version ? `v${S.launcher.version} — ` : "";
      kv4.append(el("b", null, "VODKA 启动器"), el("span", null, `${vv}请通过 VODKA Launcher 更新（BBC 模组保持不变）`));
    } else {
      kv4.append(el("b", null, "上游 LARP"), el("span", null, S.larp_update ? (S.larp_update.available ? `可更新：v${S.larp_update.current} → v${S.larp_update.latest}` : `v${S.larp_update.current}（已是最新）`) : "尚未检查"));
    }
    const kv5 = el("div", "kv"); kv5.append(el("b", null, "管理器版本"), el("span", null, "v" + (S.manager_version || "0.1.0") + (S.manager_update_available && S.catalog.manager ? ` → 可更新到 v${S.catalog.manager.version}` : "（已是最新）")));
    d.append(kv, kv2, kv3, kv4, kv5);
    const box = el("div", "actions-row");
    addButton(
      box,
      S.auto_update_mods ? "自动更新模组：开" : "自动更新模组：关",
      async () => { S = await call("set_auto_update_mods", { on: !S.auto_update_mods }); render(); },
      "开启后，每次启动都会自动下载并安装 fxceless/bbc-mods 上更新的模组包。"
    );
    addButton(box, "检查更新", checkUpdates, "检查 fxceless/bbc-mods 与 larpcity/larp 是否有更新的发布版本。");
    if (S.installed && !S.up_to_date && !S.running && (!S.launcher || S.launcher.ok)) {
      addButton(box, `将模组更新到 v${S.catalog.version}`, install, "下载最新的模组 DLL 和模组包并安装到你的启动器文件夹。");
    }
    if (S.manager_update_available && S.catalog.manager) {
      addButton(box, `将管理器更新到 v${S.catalog.manager.version}`, updateManager, "下载并替换 BBC Mod Manager，然后重启。");
    }
    addButton(box, "模组发布页", () => call("open_releases"), "在浏览器中打开 BBC Mods 的发布页面。");
    addButton(box, "LARP 发布页", () => call("open_larp_releases"), "在浏览器中打开 github.com/larpcity/larp/releases。");
    addButton(box, "VODKA 发布页", () => call("open_vodka_releases"), "在浏览器中打开 github.com/skuza-oss/vodka/releases。");
    d.append(box);
  } else {
    d.append(el("div", "desc",
      "BBC Mod Manager 会把模组所用的启动器版本放到合适位置、备份被替换的文件，并开关各个模组。" +
      "所有下载都只来自模组自己的 GitHub 发布页面，而且每次下载在改动任何东西之前都会校验（sha256）。" +
      "它不需要管理员权限，不会改动你启动器文件夹之外的任何内容，也不会在后台运行任何程序。"));
    d.append(el("div", "desc", "基于 GPL-3.0 许可的自由软件。字体：Anton 与 Barlow Condensed（SIL Open Font License）。"));
  }
}

// ------------------------------------------------------------------ focus + help

function applyFocus() {
  document.querySelectorAll(".focus").forEach((e) => e.classList.remove("focus"));
  document.body.classList.toggle("zone-list", nav[tab].zone === 0);
  const n = nav[tab];
  let z = zones[n.zone] || [];
  if (!z.length && n.zone === 1) { n.zone = 0; z = zones[0]; }
  if (!z.length) { $("help").textContent = ""; renderHints(); return; }
  n.idx[n.zone] = Math.max(0, Math.min(n.idx[n.zone], z.length - 1));
  const item = z[n.idx[n.zone]];
  item.el.classList.add("focus");
  item.el.scrollIntoView({ block: "nearest" });
  $("help").textContent = item.help || "";
  renderHints();
}

function renderHints() {
  const h = $("hints");
  h.replaceChildren();
  const hint = (keys, text) => {
    const s = el("span");
    keys.forEach((k) => s.append(el("span", "key", k)));
    s.append(text);
    h.append(s);
  };
  const n = nav[tab];
  hint(["↑", "↓"], "移动");
  if (tab === "mods" && n.zone === 1) { hint(["←", "→"], "切换"); hint(["Esc"], "返回"); }
  else if (tab !== "install" && n.zone === 1) { hint(["Enter"], "选择"); hint(["Esc"], "返回"); }
  else hint(["Enter"], "选择");
  hint(["Q", "E"], "标签页");
  hint(["P"], "启动游戏");
}

function move(d) {
  const n = nav[tab];
  const z = zones[n.zone];
  if (!z.length) return;
  let i = n.idx[n.zone];
  for (let k = 0; k < z.length; k++) {
    i = (i + d + z.length) % z.length;
    if (!z[i].disabled || n.zone === 1 || tab !== "install") break;
  }
  n.idx[n.zone] = i;
  if (n.zone === 0 && z[i].select) z[i].select(); else applyFocus();
}

function current() {
  const n = nav[tab];
  return (zones[n.zone] || [])[n.idx[n.zone]];
}

function back() {
  const n = nav[tab];
  if (n.zone === 1) { n.zone = 0; render(); }
}

function setTab(t) {
  tab = t;
  render();
}

function key(k) {
  if (!$("modal").hidden) {
    if (k === "enter") confirmBox.open && confirmBox.open(true);
    if (k === "back") confirmBox.open && confirmBox.open(false);
    return;
  }
  const c = current();
  switch (k) {
    case "up": move(-1); break;
    case "down": move(1); break;
    case "left": if (c && c.left) c.left(); else back(); break;
    case "right": if (c && c.right) c.right(); break;
    case "enter": if (c && c.act && !c.disabled) c.act(); break;
    case "back": back(); break;
    case "prevtab": setTab(TABS[(TABS.indexOf(tab) + TABS.length - 1) % TABS.length]); break;
    case "nexttab": setTab(TABS[(TABS.indexOf(tab) + 1) % TABS.length]); break;
    case "play": play(); break;
  }
}

document.addEventListener("keydown", async (e) => {
  if (capturingPadAction) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      capturingPadAction = null;
      padCapFirstBtn = null;
      render();
    }
    return;
  }
  if (capturingKeyAction) {
    e.preventDefault();
    e.stopPropagation();
    if (e.key === "Escape") {
      capturingKeyAction = null;
      kbCapMod = null;
      render();
      return;
    }
    if (e.key === "Meta") {
      return;
    }
    const modName = domModName(e);
    if (modName) {
      if (capturingKeyAction === "kb_move_mod") {
        commitKeyBind(capturingKeyAction, modName);
        return;
      }
      if (!kbCapMod) {
        kbCapMod = modName;
        render();
      }
      return;
    }
    const visfKey = domCodeToVisfKey(e);
    if (!visfKey) {
      toast(`不支持的按键：${e.code || e.key}`);
      return;
    }
    const act = capturingKeyAction;
    const mod = act === "kb_move_mod" ? null : activeEventMod(e);
    const val = mod && mod !== visfKey ? `${mod}+${visfKey}` : visfKey;
    commitKeyBind(act, val);
    return;
  }
  const map = {
    ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right",
    Enter: "enter", " ": "enter", Escape: "back", Backspace: "back",
    q: "prevtab", Q: "prevtab", e: "nexttab", E: "nexttab", p: "play", P: "play",
  };
  const k = map[e.key];
  if (k) { e.preventDefault(); key(k); }
});

document.addEventListener("keyup", (e) => {
  if (!capturingKeyAction || !kbCapMod) return;
  const modName = domModName(e);
  if (modName && modName === kbCapMod) {
    e.preventDefault();
    e.stopPropagation();
    commitKeyBind(capturingKeyAction, kbCapMod);
  }
});

document.addEventListener("mousedown", (e) => {
  if (!capturingKeyAction) return;
  const btnName = domMouseButtonToVisf(e.button);
  if (!btnName) return;
  const act = capturingKeyAction;
  const mod = act === "kb_move_mod" ? null : activeEventMod(e);
  // Let bare left-click interact with buttons (e.g. clicking the capturing button again to cancel);
  // capture LMB when paired with Alt/Ctrl/Shift, and capture RMB/MMB/Mouse4/Mouse5 anytime!
  if (btnName === "LMB" && !mod) return;
  e.preventDefault();
  e.stopPropagation();
  const val = mod ? `${mod}+${btnName}` : btnName;
  commitKeyBind(act, val);
}, true);

document.addEventListener("contextmenu", (e) => {
  if (capturingKeyAction || performance.now() < kbCapSuppressUntil) {
    e.preventDefault();
    e.stopPropagation();
  }
}, true);

document.addEventListener("auxclick", (e) => {
  if (capturingKeyAction || performance.now() < kbCapSuppressUntil) {
    e.preventDefault();
    e.stopPropagation();
  }
}, true);

document.addEventListener("click", (e) => {
  if (performance.now() < kbCapSuppressUntil) {
    e.preventDefault();
    e.stopPropagation();
  }
}, true);

document.addEventListener("wheel", (e) => {
  if (!capturingKeyAction) return;
  if (capturingKeyAction === "kb_move_mod") return;
  if (e.deltaY === 0) return;
  e.preventDefault();
  e.stopPropagation();
  const wName = e.deltaY < 0 ? "WheelUp" : "WheelDown";
  const mod = activeEventMod(e);
  const val = mod ? `${mod}+${wName}` : wName;
  commitKeyBind(capturingKeyAction, val);
}, { capture: true, passive: false });

// Controller: D-pad, A / B, LB / RB, Start.
// Only act when the manager window actually has OS focus so playing the game in the
// foreground with a controller never triggers background manager buttons (e.g. Open folder).
let winFocused = document.hasFocus();
window.addEventListener("focus", () => { winFocused = true; });
window.addEventListener("blur", () => { winFocused = false; });
listen("window-focus", (e) => { winFocused = !!e.payload; });

const padPrev = {};
async function commitPadBind(act, val) {
  capturingPadAction = null;
  padCapFirstBtn = null;
  try {
    S = await call("set_visf_padbind", { action: act, value: val });
    toast(`手柄已绑定 ${act.replace(/^pad_/, "")} → ${val}`, true);
  } catch { /* toast shown */ }
  render();
}

function pollPad() {
  const pads = navigator.getGamepads ? navigator.getGamepads() : [];
  const active = winFocused && document.hasFocus() && !document.hidden;

  if (capturingPadAction) {
    if (active) {
      const nowDown = snapshotPadButtons();
      for (const ign of [...padCapIgnore]) {
        if (!nowDown.has(ign)) padCapIgnore.delete(ign);
      }
      const fresh = [...nowDown].filter((i) => !padCapPrevDown.has(i) && !padCapIgnore.has(i));
      const released = [...padCapPrevDown].filter((i) => !nowDown.has(i) && !padCapIgnore.has(i));
      padCapPrevDown = nowDown;

      const act = capturingPadAction;
      if (fresh.length > 0) {
        const names = fresh.map((i) => PAD_BTN_NAMES[i]).filter(Boolean);
        if (padCapFirstBtn) {
          const second = names.find((n) => n !== padCapFirstBtn);
          if (second) commitPadBind(act, `${padCapFirstBtn}+${second}`);
        } else if (act === "pad_move_mod") {
          if (names[0]) commitPadBind(act, names[0]);
        } else if (names.length >= 2) {
          const first = names.find((n) => PAD_MOD_PREF.has(n)) || names[0];
          const second = names.find((n) => n !== first);
          if (second) commitPadBind(act, `${first}+${second}`);
        } else if (names[0]) {
          padCapFirstBtn = names[0];
          render();
        }
      } else if (padCapFirstBtn && released.some((i) => PAD_BTN_NAMES[i] === padCapFirstBtn)) {
        commitPadBind(act, padCapFirstBtn);
      }
    }
    // Keep padPrev synced so releasing captured buttons never triggers menu navigation next frame.
    for (const p of pads) {
      if (!p) continue;
      for (const b of [0, 1, 4, 5, 9, 12, 13, 14, 15]) {
        padPrev[p.index + ":" + b] = !!(p.buttons[b] && p.buttons[b].pressed);
      }
    }
    requestAnimationFrame(pollPad);
    return;
  }

  for (const p of pads) {
    if (!p) continue;
    const map = { 12: "up", 13: "down", 14: "left", 15: "right", 0: "enter", 1: "back", 4: "prevtab", 5: "nexttab", 9: "play" };
    for (const [b, k] of Object.entries(map)) {
      const down = !!(p.buttons[b] && p.buttons[b].pressed);
      const id = p.index + ":" + b;
      if (active && down && !padPrev[id]) key(k);
      padPrev[id] = down;
    }
    const ay = p.axes[1] || 0, ax = p.axes[0] || 0;
    const stick = ay < -0.6 ? "up" : ay > 0.6 ? "down" : ax < -0.6 ? "left" : ax > 0.6 ? "right" : null;
    const sid = p.index + ":stick";
    if (active && stick && padPrev[sid] !== stick) key(stick);
    padPrev[sid] = stick;
  }
  requestAnimationFrame(pollPad);
}
requestAnimationFrame(pollPad);

// ------------------------------------------------------------------ actions

function setBusy(b) {
  busy = b;
  render();
}

function progress(show, stage, done, total) {
  $("progress").hidden = !show;
  const bar = $("bar");
  if (!show) return;
  const pct = total ? Math.round((done / total) * 100) : 0;
  bar.classList.toggle("indeterminate", !total);
  bar.style.width = pct + "%";
  const mb = (x) => (x / 1048576).toFixed(1);
  $("progress-text").textContent = total && stage.startsWith("Downloading")
    ? `${stage}  ${mb(done)} / ${mb(total)} MB` : total ? `${stage}  ${pct}%` : stage + "…";
}

listen("progress", (e) => progress(true, e.payload.stage, e.payload.done, e.payload.total));

async function pickFolder() {
  try { S = await call("pick_folder"); } catch { return; }
  render();
  if (S.root) toast("已设置启动器文件夹。", true);
}

async function selectLauncher(path) {
  if (busy) return;
  try { S = await call("select_launcher", { path }); } catch { return; }
  render();
  const fam = S.launcher && S.launcher.family ? S.launcher.family : "启动器";
  toast(`已切换到 ${fam}。`, true);
}

async function pickGameDir() {
  if (busy || (S && S.running)) return;
  try { S = await call("pick_game_dir"); } catch { return; }
  render();
  if (S.mandy_patch && S.mandy_patch.game_dir) toast("已设置 Xbox 版游戏文件夹。", true);
}

async function applyMandyPatch() {
  if (busy || !S) return;
  if (S.running) { toast("请先关闭 Xbox 版游戏，再给贴图文件打补丁。"); return; }
  const ok = await confirmBox(
    "应用 Mandy 皮肤/乳晕补丁？",
    "会把 data\\ttdb\\peds\\ttdb_peds_1_3.ttpf 备份为 ttdb_peds_1_3.ttpf.bbc-orig，并仅修补 Mandy 的胸部漫反射贴图（#988），换上肤色匹配的玫瑰棕色乳晕（约需 2 秒）。Lucia、Vicki 以及所有其它贴图都不会被改动。",
    "应用补丁"
  );
  if (!ok) return;
  setBusy(true);
  progress(true, "正在准备 Mandy 乳晕补丁", 0, 0);
  try {
    S = await call("apply_mandy_patch");
    if (S.mandy_patch && S.mandy_patch.state === "patched") {
      banner("Mandy 乳晕补丁已应用", "原始文件已备份为 ttdb_peds_1_3.ttpf.bbc-orig。");
    } else {
      toast("补丁已取消 —— 未选择 Xbox 版游戏文件夹。", true);
    }
  } catch {
    banner("Mandy 补丁失败", "请查看右侧的提示信息。", true);
  } finally {
    progress(false);
    setBusy(false);
  }
}

async function restoreMandyPatch() {
  if (busy || !S) return;
  if (S.running) { toast("请先关闭 Xbox 版游戏，再还原贴图文件。"); return; }
  const ok = await confirmBox(
    "还原原始贴图？",
    "从 ttdb_peds_1_3.ttpf.bbc-orig 还原未经修改的原版 ttdb_peds_1_3.ttpf。",
    "还原"
  );
  if (!ok) return;
  setBusy(true);
  progress(true, "正在还原原始贴图", 0, 0);
  try {
    S = await call("restore_mandy_patch");
    banner("原始贴图已还原", "Mandy 的贴图已恢复为原版。");
  } catch {
    banner("还原失败", "请查看右侧的提示信息。", true);
  } finally {
    progress(false);
    setBusy(false);
  }
}

async function applyPesterPatch(skipConfirm) {
  if (busy || !S) return false;
  if (S.running) { toast("请先关闭 Xbox 版游戏，再给 UI 归档打补丁。"); return false; }
  if (skipConfirm !== true) {
    const ok = await confirmBox(
      "应用 Pester 与 Fappages 界面美术补丁？",
      "会把 data\\ttdb\\ui\\ttdb_ui.ttpf 备份为 ttdb_ui.ttpf.bbc-orig，并仅修补 52 个未使用的槽位，写入 50 张 Pester AI 头像以及自定义的 Pester（火焰）和 Fappages（\"FP\"）手机应用图标（约需 0.5 秒）。所有原版 UI 和 HUD 贴图都不会被改动。",
      "应用补丁"
    );
    if (!ok) return false;
  }
  setBusy(true);
  progress(true, "正在应用 Pester 与 Fappages 界面美术补丁", 0, 0);
  try {
    S = await call("apply_pester_patch");
    if (S.pester_patch && S.pester_patch.state === "patched") {
      banner("Pester 与 Fappages 界面补丁已应用", "原始文件已备份为 ttdb_ui.ttpf.bbc-orig。");
      return true;
    } else {
      toast("补丁已取消 —— 未选择 Xbox 版游戏文件夹。", true);
      return false;
    }
  } catch {
    banner("Pester 界面补丁失败", "请查看右侧的提示信息。", true);
    return false;
  } finally {
    progress(false);
    setBusy(false);
  }
}

async function restorePesterPatch() {
  if (busy || !S) return;
  if (S.running) { toast("请先关闭 Xbox 版游戏，再还原 UI 归档。"); return; }
  const ok = await confirmBox(
    "还原原始 UI 归档？",
    "从 ttdb_ui.ttpf.bbc-orig 还原未经修改的原版 ttdb_ui.ttpf。",
    "还原"
  );
  if (!ok) return;
  setBusy(true);
  progress(true, "正在还原原始 UI 归档", 0, 0);
  try {
    S = await call("restore_pester_patch");
    banner("原始 UI 归档已还原", "ttdb_ui.ttpf 已恢复为原版。");
  } catch {
    banner("还原失败", "请查看右侧的提示信息。", true);
  } finally {
    progress(false);
    setBusy(false);
  }
}

async function updateLarp() {
  if (busy || !S || !S.larp_update) return;
  if (!S.larp_update.available && !S.legacy_compiled_exe) return;
  const title = S.legacy_compiled_exe
    ? `要安装原版 LARP v${S.larp_update.latest} 吗？`
    : `要将 LARP 更新到 v${S.larp_update.latest} 吗？`;
  const ok = await confirmBox(
    title,
    `会从 github.com/larpcity/larp 下载官方原版 LARP v${S.larp_update.latest} 并就地更新你的文件夹。你的通用模组、mods.ini、自定义电台、存档和着色器缓存都会保持不变。`,
    S.legacy_compiled_exe ? "安装原版 LARP" : "更新 LARP"
  );
  if (!ok) return;
  setBusy(true);
  progress(true, "正在检查 larpcity/larp 的发布版本", 0, 0);
  try {
    S = await call("update_larp");
    banner(`原版 LARP v${S.larp_update ? S.larp_update.current : ""} 已就绪`, "你的模组、自定义电台和存档均已保留。");
  } catch {
    banner("LARP 更新失败", "请查看右侧的提示信息。", true);
  } finally {
    progress(false);
    setBusy(false);
  }
}

async function installStockLarp() {
  if (busy) return;
  if (!S || !S.larp_update) {
    try { S = await call("check_larp_update"); render(); } catch { setTab("install"); return; }
  }
  await updateLarp();
}

async function install() {
  if (busy) return;
  setBusy(true);
  progress(true, "正在开始", 0, 0);
  try {
    S = await call("install_online");
    banner("模组支持已安装", "选择你的模组，然后点击“启动游戏”。");
  } catch {
    banner("安装失败", "没有改动任何内容。请查看右侧的提示信息。", true);
  } finally {
    progress(false);
    setBusy(false);
  }
}

async function installZip() {
  if (busy) return;
  setBusy(true);
  try {
    let r = await call("install_file", { path: null, force: false });
    if (r.unknown) {
      setBusy(false);
      const ok = await confirmBox("未知的安装包",
        "这个 zip 不在最新发布版本列出的清单中，因此无法校验。只有在你信任它的来源时才安装。仍要安装吗？",
        "仍然安装");
      if (!ok) return;
      setBusy(true);
      r = await call("install_file", { path: r.path, force: true });
    }
    if (r.status) { S = r.status; banner("模组支持已安装", "选择你的模组，然后点击“启动游戏”。"); }
  } catch {
    banner("安装失败", "请查看右侧的提示信息。", true);
  } finally {
    progress(false);
    setBusy(false);
  }
}

async function restore() {
  if (busy) return;
  const ok = await confirmBox("要还原为原始文件吗？",
    "这会把启动器文件恢复成安装模组支持之前的样子。你在 mods.ini 中的模组选择仍会保留。",
    "还原");
  if (!ok) return;
  setBusy(true);
  try {
    S = await call("restore");
    banner("已还原为原始文件", "模组支持已关闭。随时可以重新安装。");
  } catch { /* toast shown */ } finally { setBusy(false); }
}

async function play() {
  if (!S || $("btn-play").disabled) return;
  if (needsPesterPatch()) {
    const applyNow = await confirmBox(
      "Pester 与 Fappages 界面美术补丁尚未应用",
      "VISF 已启用，但 Pester 与 Fappages 界面美术补丁尚未应用（Pester 只会显示原版的占位卡片和图标）。\n\n点击“立即应用”可在约 0.4 秒内完成打补丁后再启动，或选择“仍然启动”。",
      "立即应用",
      "仍然启动"
    );
    if (applyNow) {
      const ok = await applyPesterPatch(true);
      if (!ok) return;
    }
  }
  try {
    const isVodkaGui = S.launcher && S.launcher.family === "VODKA" && S.start && S.start.toLowerCase() === "vodka-launcher.exe";
    S = await call("play");
    banner(
      "正在启动",
      isVodkaGui
        ? "已打开 VODKA Launcher —— 请在 VODKA Launcher 中点击 Play 启动游戏（你的 BBC 模组会生效）。"
        : "游戏会在独立窗口中打开。"
    );
  } catch { /* toast shown */ }
  render();
}

async function updateManager() {
  if (busy) return;
  setBusy(true);
  progress(true, "正在检查管理器发布版本", 0, 0);
  try {
    await call("update_manager");
  } catch {
    banner("管理器更新失败", "请查看右侧的提示信息。", true);
    progress(false);
    setBusy(false);
  }
}

async function autoUpdateModsIfReady() {
  if (busy || !S || !S.auto_update_mods || !S.root || !S.installed || S.up_to_date || S.running) return;
  if (S.catalog_source !== "online") return;
  if (S.launcher && !S.launcher.ok) return;
  setBusy(true);
  progress(true, `正在自动更新模组到 v${S.catalog.version}`, 0, 0);
  try {
    S = await call("install_online");
    banner(`模组已自动更新到 v${S.catalog.version}`, "来自 fxceless/bbc-mods 的最新模组已就绪。");
  } catch {
    toast("自动更新失败 —— 请点击“更新模组”重试。");
  } finally {
    progress(false);
    setBusy(false);
  }
}

async function checkUpdates() {
  try {
    S = await call("refresh_catalog");
    if (S.installed && !S.up_to_date && S.auto_update_mods && !S.running && (!S.launcher || S.launcher.ok)) {
      await autoUpdateModsIfReady();
    } else if (S.installed && !S.up_to_date) {
      toast(`v${S.catalog.version} 已发布 —— 请点击“更新模组”安装最新的 DLL。`, true);
    } else {
      toast("模组已是最新版本。", true);
    }
  } catch { /* toast shown */ }
  render();
}

$("btn-pick").onclick = pickFolder;
$("btn-update-larp").onclick = updateLarp;
$("btn-getlarp").onclick = () => call("open_larp_releases");
$("btn-getlarp2").onclick = () => call("open_larp_releases");
$("btn-getvodka").onclick = () => call("open_vodka_releases");
$("btn-install").onclick = install;
$("btn-zip").onclick = installZip;
$("btn-restore").onclick = restore;
$("btn-gomods").onclick = () => setTab("mods");
$("btn-play").onclick = play;
$("win-min").onclick = () => appWindow.minimize();
$("win-close").onclick = () => appWindow.close();
document.querySelectorAll(".tabs button").forEach((b) => (b.onclick = () => setTab(b.dataset.tab)));
document.addEventListener("contextmenu", (e) => e.preventDefault());

// ------------------------------------------------------------------ the skyline

(function skyline() {
  const svg = $("skyline");
  let seed = 7;
  const rnd = () => ((seed = (seed * 16807) % 2147483647) / 2147483647);
  let x = 0, d = "M0 300";
  while (x < 1600) {
    const w = 26 + rnd() * 60;
    const h = 40 + rnd() * (x > 520 && x < 900 ? 230 : 120);
    d += ` L${x.toFixed(0)} ${300 - h} L${(x + w).toFixed(0)} ${300 - h}`;
    if (rnd() > 0.82) d += ` L${(x + w / 2).toFixed(0)} ${300 - h - 30} L${(x + w / 2 + 2).toFixed(0)} ${300 - h}`;
    x += w;
  }
  d += " L1600 300 Z";
  const p = document.createElementNS("http://www.w3.org/2000/svg", "path");
  p.setAttribute("d", d);
  p.setAttribute("fill", "#1a0830");
  svg.append(p);
})();

// ------------------------------------------------------------------ start

(async () => {
  await refresh();
  if (S && !S.root) setTab("install");
  invoke("refresh_catalog").then(async (s) => {
    S = s;
    render();
    await autoUpdateModsIfReady();
  }).catch(() => {});
  setInterval(async () => {
    if (busy || !$("modal").hidden) return;
    try {
      const s = await invoke("get_status");
      const changed = !S
        || s.running !== S.running
        || s.installed !== S.installed
        || s.install_mode !== S.install_mode
        || s.legacy_compiled_exe !== S.legacy_compiled_exe
        || (s.larp_update && s.larp_update.latest) !== (S.larp_update && S.larp_update.latest)
        || (s.mandy_patch && s.mandy_patch.state) !== (S.mandy_patch && S.mandy_patch.state)
        || (s.mandy_patch && s.mandy_patch.backup) !== (S.mandy_patch && S.mandy_patch.backup)
        || (s.mandy_patch && s.mandy_patch.game_dir) !== (S.mandy_patch && S.mandy_patch.game_dir)
        || (s.pester_patch && s.pester_patch.state) !== (S.pester_patch && S.pester_patch.state)
        || (s.pester_patch && s.pester_patch.backup) !== (S.pester_patch && S.pester_patch.backup)
        || (s.pester_patch && s.pester_patch.game_dir) !== (S.pester_patch && S.pester_patch.game_dir)
        || JSON.stringify(s.switches) !== JSON.stringify(S.switches)
        || JSON.stringify(s.visf_keybinds) !== JSON.stringify(S.visf_keybinds);
      S = s;
      if (changed && !capturingKeyAction && !capturingPadAction) render(); else renderPlay();
    } catch { /* ignore */ }
  }, 3000);
})();
