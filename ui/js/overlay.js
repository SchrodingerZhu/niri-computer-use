import {
  ICONS,
  applyM3Theme,
  formatRemaining,
  invokeCmd,
  listenSnapshot,
  startWindowDrag,
} from "./shared.js";

let latest = null;

const pill = document.getElementById("overlay-pill");
const grip = document.getElementById("drag-grip");
const statusChip = document.getElementById("status-chip");
const statusLabel = document.getElementById("status-label");
const togCapture = document.getElementById("tog-capture");
const togAtspi = document.getElementById("tog-atspi");
const togInput = document.getElementById("tog-input");
const togVcam = document.getElementById("tog-vcam");
const togVoice = document.getElementById("tog-voice");
const approvalBtns = document.getElementById("approval-btns");
const sessionBtns = document.getElementById("session-btns");
const btnAllow = document.getElementById("btn-allow");
const btnDeny = document.getElementById("btn-deny");
const btnPauseResume = document.getElementById("btn-pause-resume");
const btnStop = document.getElementById("btn-stop");
const btnExpand = document.getElementById("btn-expand");

grip.innerHTML = ICONS.grip;
togCapture.innerHTML = ICONS.screen;
togAtspi.innerHTML = ICONS.atspi;
togInput.innerHTML = ICONS.input;
togVcam.innerHTML = ICONS.vcam;
togVoice.innerHTML = ICONS.voiceOn;
btnExpand.innerHTML = ICONS.expand;

grip.addEventListener("mousedown", () => startWindowDrag());
statusChip.addEventListener("mousedown", () => startWindowDrag());

function activeCaps(snap) {
  if (!snap || !snap.lease || snap.lease.state === "stopped") return null;
  return snap.lease;
}

function render(snap) {
  if (!snap) return;
  latest = snap;
  applyM3Theme(snap.theme);

  const pending = (snap.pending_approvals || [])[0] || null;
  const state = snap.lease.state;
  const caps = activeCaps(snap);
  const rem = formatRemaining(snap.remaining_seconds);
  const pinSuffix = caps && caps.pinned_window_id ? ` \u00B7 #${caps.pinned_window_id}` : "";

  pill.className = "overlay-pill";
  statusChip.className = "status-chip";

  if (pending) {
    pill.classList.add("state-pending");
    statusChip.classList.add("pending");
    statusLabel.textContent = "Requesting Access";
    approvalBtns.classList.remove("hidden");
    sessionBtns.classList.add("hidden");
  } else if (state === "active") {
    pill.classList.add("state-active");
    statusChip.classList.add("active");
    statusLabel.textContent = `Sharing \u00B7 ${rem}${pinSuffix}`;
    approvalBtns.classList.add("hidden");
    sessionBtns.classList.remove("hidden");
    btnPauseResume.className = "m3-btn sm tonal";
    btnPauseResume.innerHTML = `${ICONS.pause}<span>Pause</span>`;
  } else if (state === "paused") {
    pill.classList.add("state-paused");
    statusChip.classList.add("paused");
    statusLabel.textContent = `Paused \u00B7 ${rem}${pinSuffix}`;
    approvalBtns.classList.add("hidden");
    sessionBtns.classList.remove("hidden");
    btnPauseResume.className = "m3-btn sm amber";
    btnPauseResume.innerHTML = `${ICONS.play}<span>Resume</span>`;
  } else {
    statusChip.classList.add("stopped");
    statusLabel.textContent = "Stopped";
    approvalBtns.classList.add("hidden");
    sessionBtns.classList.add("hidden");
  }

  btnStop.innerHTML = `${ICONS.stop}<span>Stop</span>`;

  togCapture.classList.toggle("on", Boolean(caps && caps.allow_capture));
  togAtspi.classList.toggle("on", Boolean(caps && caps.allow_atspi));
  togInput.classList.toggle("on", Boolean(caps && caps.allow_input));

  const vcamLive = Boolean(snap.virtual_camera && snap.virtual_camera.running);
  togVcam.classList.toggle("on", Boolean(caps && caps.allow_virtual_camera) && !vcamLive);
  togVcam.classList.toggle("live-cam", vcamLive);

  const muted = Boolean(snap.voice && snap.voice.muted);
  togVoice.innerHTML = muted ? ICONS.voiceMuted : ICONS.voiceOn;
  togVoice.classList.toggle("on", !muted);
  togVoice.classList.toggle("muted", muted);
}

togCapture.addEventListener("click", async () => {
  const c = activeCaps(latest);
  if (!c) return;
  render(await invokeCmd("cmd_update_capabilities", { patch: { allow_capture: !c.allow_capture } }));
});

togAtspi.addEventListener("click", async () => {
  const c = activeCaps(latest);
  if (!c) return;
  render(await invokeCmd("cmd_update_capabilities", { patch: { allow_atspi: !c.allow_atspi } }));
});

togInput.addEventListener("click", async () => {
  const c = activeCaps(latest);
  if (!c) return;
  render(await invokeCmd("cmd_update_capabilities", { patch: { allow_input: !c.allow_input } }));
});

togVcam.addEventListener("click", async () => {
  const c = activeCaps(latest);
  if (!c) return;
  render(
    await invokeCmd("cmd_update_capabilities", {
      patch: { allow_virtual_camera: !c.allow_virtual_camera },
    })
  );
});

togVoice.addEventListener("click", async () => {
  if (!latest) return;
  render(
    await invokeCmd("cmd_update_voice", {
      patch: { muted: !latest.voice.muted },
    })
  );
});

btnPauseResume.addEventListener("click", async () => {
  if (!latest) return;
  if (latest.lease.state === "active") {
    render(await invokeCmd("cmd_pause_session"));
  } else if (latest.lease.state === "paused") {
    render(await invokeCmd("cmd_resume_session"));
  }
});

btnStop.addEventListener("click", async () => {
  render(await invokeCmd("cmd_stop_session"));
});

btnAllow.addEventListener("click", async () => {
  const pending = latest && (latest.pending_approvals || [])[0];
  if (!pending) return;
  render(
    await invokeCmd("cmd_resolve_approval", {
      params: {
        id: pending.id,
        approved: true,
        duration_secs: pending.duration_secs,
        capabilities: pending.capabilities,
        note: null,
      },
    })
  );
});

btnDeny.addEventListener("click", async () => {
  const pending = latest && (latest.pending_approvals || [])[0];
  if (!pending) return;
  render(
    await invokeCmd("cmd_resolve_approval", {
      params: {
        id: pending.id,
        approved: false,
        duration_secs: null,
        capabilities: null,
        note: "Denied from floating bar",
      },
    })
  );
});

btnExpand.addEventListener("click", async () => {
  await invokeCmd("cmd_open_dashboard");
});

(async () => {
  await listenSnapshot(render);
  render(await invokeCmd("cmd_get_snapshot"));
})();
