import {
  ICONS,
  applyM3Theme,
  formatRemaining,
  invokeCmd,
  listenSnapshot,
} from "./shared.js";
import { initDropdown, setSelectOptions } from "./dropdown.js";

let latest = null;
let draftCaps = {
  allow_capture: true,
  allow_atspi: true,
  allow_input: true,
  allow_virtual_camera: false,
  pinned_window_id: null,
};
let approvalDraft = null;
let approvalRequestId = null;

document.getElementById("brand-emblem").innerHTML = ICONS.screen;
document.getElementById("ico-cap").innerHTML = ICONS.screen;
document.getElementById("ico-atspi").innerHTML = ICONS.atspi;
document.getElementById("ico-inp").innerHTML = ICONS.input;
document.getElementById("ico-vcam").innerHTML = ICONS.vcam;

const hdrChip = document.getElementById("hdr-status-chip");
const hdrText = document.getElementById("hdr-status-text");
const hdrTheme = document.getElementById("hdr-theme-badge");
const hdrOutput = document.getElementById("hdr-output-badge");

const btnStart15 = document.getElementById("btn-start-15m");
const btnStart60 = document.getElementById("btn-start-60m");
const btnStartInf = document.getElementById("btn-start-inf");
const btnHdrPause = document.getElementById("btn-hdr-pause");
const btnHdrResume = document.getElementById("btn-hdr-resume");
const btnHdrStop = document.getElementById("btn-hdr-stop");

const hero = document.getElementById("approval-hero");
const heroReason = document.getElementById("approval-reason");
const heroCount = document.getElementById("approval-Queue-count");
const apChipCap = document.getElementById("ap-chip-capture");
const apChipAtspi = document.getElementById("ap-chip-atspi");
const apChipInput = document.getElementById("ap-chip-input");
const apChipVcam = document.getElementById("ap-chip-vcam");
const apDurChips = Array.from(document.querySelectorAll(".ap-dur-chip"));

const swCapture = document.getElementById("sw-capture");
const swAtspi = document.getElementById("sw-atspi");
const swInput = document.getElementById("sw-input");
const swVcam = document.getElementById("sw-vcam");
const selPinWindow = document.getElementById("sel-pin-window");
const selVcamDev = document.getElementById("sel-vcam-dev");
const selVcamFps = document.getElementById("sel-vcam-fps");
const vcamStatusLine = document.getElementById("vcam-status-line");

initDropdown(selPinWindow);
initDropdown(selVcamDev);
initDropdown(selVcamFps);

const swVoiceMute = document.getElementById("sw-voice-mute");
const inpVoiceId = document.getElementById("inp-voice-id");
const inpVoiceRate = document.getElementById("inp-voice-rate");
const rngVolume = document.getElementById("rng-volume");
const lblVolume = document.getElementById("lbl-volume");
const swAnnounce = document.getElementById("sw-announce");
const inpPreview = document.getElementById("inp-preview-text");
const kdlSnippet = document.getElementById("kdl-snippet");

const auditList = document.getElementById("audit-list");
const auditCount = document.getElementById("audit-count");

function setSwitch(el, on) {
  el.classList.toggle("checked", Boolean(on));
}

function render(snap) {
  if (!snap) return;
  latest = snap;
  applyM3Theme(snap.theme);

  hdrTheme.textContent =
    snap.theme.source === "dank-material-shell" ? "DMS Material You" : "M3 Expressive";
  hdrOutput.textContent = snap.focused_output
    ? `Output: ${snap.focused_output}`
    : `${(snap.outputs || []).length} output(s)`;

  const st = snap.lease.state;
  const rem = formatRemaining(snap.remaining_seconds);
  hdrChip.className = "status-chip";

  if (st === "active") {
    hdrChip.classList.add("active");
    hdrText.textContent = `Active \u00B7 ${rem}`;
    draftCaps = {
      allow_capture: snap.lease.allow_capture,
      allow_atspi: snap.lease.allow_atspi,
      allow_input: snap.lease.allow_input,
      allow_virtual_camera: snap.lease.allow_virtual_camera,
      pinned_window_id: snap.lease.pinned_window_id ?? null,
    };
  } else if (st === "paused") {
    hdrChip.classList.add("paused");
    hdrText.textContent = `Paused \u00B7 ${rem}`;
    draftCaps = {
      allow_capture: snap.lease.allow_capture,
      allow_atspi: snap.lease.allow_atspi,
      allow_input: snap.lease.allow_input,
      allow_virtual_camera: snap.lease.allow_virtual_camera,
      pinned_window_id: snap.lease.pinned_window_id ?? null,
    };
  } else {
    hdrChip.classList.add("stopped");
    hdrText.textContent = "Stopped (Denied)";
  }

  const running = st !== "stopped";
  btnStart15.classList.toggle("hidden", running);
  btnStart60.classList.toggle("hidden", running);
  btnStartInf.classList.toggle("hidden", running);
  btnHdrPause.classList.toggle("hidden", st !== "active");
  btnHdrResume.classList.toggle("hidden", st !== "paused");
  btnHdrStop.classList.toggle("hidden", !running);

  // Pending approval hero card
  const approvals = snap.pending_approvals || [];
  if (approvals.length > 0) {
    const req = approvals[0];
    hero.classList.remove("hidden");
    heroReason.textContent = req.reason;
    heroCount.textContent =
      approvals.length > 1 ? `1 of ${approvals.length} pending` : "Awaiting operator decision";
    if (approvalRequestId !== req.id) {
      approvalRequestId = req.id;
      approvalDraft = {
        duration_secs: req.duration_secs ?? 900,
        capabilities: { ...req.capabilities },
      };
    }
    apChipCap.classList.toggle("selected", approvalDraft.capabilities.allow_capture);
    apChipAtspi.classList.toggle("selected", approvalDraft.capabilities.allow_atspi);
    apChipInput.classList.toggle("selected", approvalDraft.capabilities.allow_input);
    apChipVcam.classList.toggle("selected", approvalDraft.capabilities.allow_virtual_camera);
    const durVal = approvalDraft.duration_secs === null ? 0 : approvalDraft.duration_secs;
    for (const ch of apDurChips) {
      ch.classList.toggle("selected", Number(ch.dataset.dur) === durVal);
    }
  } else {
    hero.classList.add("hidden");
    approvalRequestId = null;
    approvalDraft = null;
  }

  // Switches
  setSwitch(swCapture, draftCaps.allow_capture);
  setSwitch(swAtspi, draftCaps.allow_atspi);
  setSwitch(swInput, draftCaps.allow_input);
  setSwitch(swVcam, draftCaps.allow_virtual_camera);

  // Window pinning dropdown
  const curPin = draftCaps.pinned_window_id ? String(draftCaps.pinned_window_id) : "";
  const eligibleWins = (snap.windows || []).filter((w) => !w.is_protected_window);
  const pinOpts = [{ value: "", label: "All Windows (Unpinned)" }];
  for (const w of eligibleWins) {
    const app = w.app_id || "app";
    const title = (w.title || "Untitled").slice(0, 48);
    pinOpts.push({
      value: String(w.id),
      label: `#${w.id} \u00B7 ${app} \u2014 ${title}`,
    });
  }
  const resolvedPin = pinOpts.some((o) => o.value === curPin) ? curPin : "";
  setSelectOptions(selPinWindow, pinOpts, resolvedPin);

  // Virtual camera devices & status
  const vc = snap.virtual_camera;
  const prevDev = selVcamDev.value;
  const devOpts = [{ value: "", label: "Auto-detect v4l2loopback" }];
  for (const d of vc.available_devices || []) {
    devOpts.push({
      value: d.path,
      label: `${d.path} \u2014 ${d.name}${d.is_loopback ? " (loopback)" : " (hardware)"}`,
    });
  }
  const desiredDev = vc.device || prevDev || "";
  const resolvedDev = devOpts.some((o) => o.value === desiredDev) ? desiredDev : "";
  setSelectOptions(selVcamDev, devOpts, resolvedDev);
  if (vc.running) {
    vcamStatusLine.textContent = vc.paused_slate
      ? `Paused slate active on ${vc.device} (${vc.fps} fps)`
      : `Streaming live to ${vc.device} (${vc.width}x${vc.height} @ ${vc.fps} fps)`;
  } else if (vc.last_error) {
    vcamStatusLine.textContent = `Camera error: ${vc.last_error}`;
  } else {
    vcamStatusLine.textContent = "Virtual camera stopped";
  }

  // Voice
  const v = snap.voice;
  setSwitch(swVoiceMute, !v.muted);
  setSwitch(swAnnounce, v.config.announce_requests);
  if (document.activeElement !== inpVoiceId) inpVoiceId.value = v.config.voice;
  if (document.activeElement !== inpVoiceRate) inpVoiceRate.value = v.config.rate;
  const pct = Math.round(v.config.volume * 100);
  if (document.activeElement !== rngVolume) rngVolume.value = String(pct);
  lblVolume.textContent = `${pct}%`;

  kdlSnippet.textContent = snap.niri_window_rule_kdl || "";

  // Audit feed
  const entries = snap.audit_log || [];
  auditCount.textContent = `${entries.length} event(s)`;
  auditList.innerHTML = "";
  for (const item of entries) {
    const row = document.createElement("div");
    row.className = "audit-item";
    const tStr = (item.timestamp_iso || "").slice(11, 19);

    const cTime = document.createElement("span");
    cTime.className = "audit-time";
    cTime.textContent = tStr;

    const cTool = document.createElement("span");
    cTool.className = "audit-tool";
    cTool.textContent = item.tool;

    const cSum = document.createElement("span");
    cSum.className = "audit-summary";
    cSum.textContent = item.summary;

    const cBadge = document.createElement("span");
    cBadge.className = `outcome-badge ${item.outcome}`;
    cBadge.textContent = item.outcome.replaceAll("_", " ");

    row.append(cTime, cTool, cSum, cBadge);
    auditList.appendChild(row);
  }
}

async function startSession(durationSecs) {
  render(
    await invokeCmd("cmd_start_session", {
      durationSecs,
      capabilities: draftCaps,
      reason: "Started manually in Control Center",
    })
  );
}

btnStart15.addEventListener("click", () => startSession(15 * 60));
btnStart60.addEventListener("click", () => startSession(60 * 60));
btnStartInf.addEventListener("click", () => startSession(null));

btnHdrPause.addEventListener("click", async () => {
  render(await invokeCmd("cmd_pause_session"));
});
btnHdrResume.addEventListener("click", async () => {
  render(await invokeCmd("cmd_resume_session"));
});
btnHdrStop.addEventListener("click", async () => {
  render(await invokeCmd("cmd_stop_session"));
});

async function toggleCapability(field) {
  draftCaps[field] = !draftCaps[field];
  setSwitch(
    {
      allow_capture: swCapture,
      allow_atspi: swAtspi,
      allow_input: swInput,
      allow_virtual_camera: swVcam,
    }[field],
    draftCaps[field]
  );
  if (latest && latest.lease.state !== "stopped") {
    render(await invokeCmd("cmd_update_capabilities", { patch: { [field]: draftCaps[field] } }));
  }
}

swCapture.addEventListener("click", () => toggleCapability("allow_capture"));
swAtspi.addEventListener("click", () => toggleCapability("allow_atspi"));
swInput.addEventListener("click", () => toggleCapability("allow_input"));
swVcam.addEventListener("click", () => toggleCapability("allow_virtual_camera"));

selPinWindow.addEventListener("change", async () => {
  const val = selPinWindow.value ? Number(selPinWindow.value) : null;
  draftCaps.pinned_window_id = val;
  if (latest && latest.lease.state !== "stopped") {
    render(
      await invokeCmd("cmd_update_capabilities", {
        patch: { update_pinned_window: true, pinned_window_id: val },
      })
    );
  }
});

// Approval Hero interactions
apChipCap.addEventListener("click", () => {
  if (!approvalDraft) return;
  approvalDraft.capabilities.allow_capture = !approvalDraft.capabilities.allow_capture;
  render(latest);
});
apChipAtspi.addEventListener("click", () => {
  if (!approvalDraft) return;
  approvalDraft.capabilities.allow_atspi = !approvalDraft.capabilities.allow_atspi;
  render(latest);
});
apChipInput.addEventListener("click", () => {
  if (!approvalDraft) return;
  approvalDraft.capabilities.allow_input = !approvalDraft.capabilities.allow_input;
  render(latest);
});
apChipVcam.addEventListener("click", () => {
  if (!approvalDraft) return;
  approvalDraft.capabilities.allow_virtual_camera =
    !approvalDraft.capabilities.allow_virtual_camera;
  render(latest);
});

for (const ch of apDurChips) {
  ch.addEventListener("click", () => {
    if (!approvalDraft) return;
    const v = Number(ch.dataset.dur);
    approvalDraft.duration_secs = v === 0 ? null : v;
    render(latest);
  });
}

document.getElementById("btn-hero-allow").addEventListener("click", async () => {
  if (!approvalRequestId || !approvalDraft) return;
  render(
    await invokeCmd("cmd_resolve_approval", {
      params: {
        id: approvalRequestId,
        approved: true,
        duration_secs: approvalDraft.duration_secs,
        capabilities: {
          ...approvalDraft.capabilities,
          pinned_window_id: draftCaps.pinned_window_id,
        },
        note: null,
      },
    })
  );
});

document.getElementById("btn-hero-deny").addEventListener("click", async () => {
  if (!approvalRequestId) return;
  render(
    await invokeCmd("cmd_resolve_approval", {
      params: {
        id: approvalRequestId,
        approved: false,
        duration_secs: null,
        capabilities: null,
        note: "Denied in Control Center",
      },
    })
  );
});

// Virtual camera controls
document.getElementById("btn-vcam-start").addEventListener("click", async () => {
  const device = selVcamDev.value || null;
  const fps = Number(selVcamFps.value) || 20;
  render(await invokeCmd("cmd_virtual_camera", { action: "start", device, fps }));
});
document.getElementById("btn-vcam-stop").addEventListener("click", async () => {
  render(await invokeCmd("cmd_virtual_camera", { action: "stop", device: null, fps: null }));
});

// Voice controls
swVoiceMute.addEventListener("click", async () => {
  if (!latest) return;
  render(await invokeCmd("cmd_update_voice", { patch: { muted: !latest.voice.muted } }));
});

swAnnounce.addEventListener("click", async () => {
  if (!latest) return;
  render(
    await invokeCmd("cmd_update_voice", {
      patch: { announce_requests: !latest.voice.config.announce_requests },
    })
  );
});

async function commitVoiceFields() {
  render(
    await invokeCmd("cmd_update_voice", {
      patch: {
        voice: inpVoiceId.value,
        rate: inpVoiceRate.value,
        volume: Number(rngVolume.value) / 100.0,
      },
    })
  );
}

inpVoiceId.addEventListener("change", commitVoiceFields);
inpVoiceRate.addEventListener("change", commitVoiceFields);
rngVolume.addEventListener("input", () => {
  lblVolume.textContent = `${rngVolume.value}%`;
});
rngVolume.addEventListener("change", commitVoiceFields);

document.getElementById("btn-speak-preview").addEventListener("click", async () => {
  const text = inpPreview.value.trim();
  if (!text) return;
  render(await invokeCmd("cmd_speak", { text, interrupt: true }));
});

document.getElementById("btn-stop-speech").addEventListener("click", async () => {
  render(await invokeCmd("cmd_stop_speaking"));
});

(async () => {
  await listenSnapshot(render);
  render(await invokeCmd("cmd_get_snapshot"));
})();
