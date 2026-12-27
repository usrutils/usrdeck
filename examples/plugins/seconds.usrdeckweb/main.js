// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

const ring = document.getElementById("ring");
const time = document.getElementById("time");

function draw() {
  const { color, seconds } = usrdeck.settings;
  const now = new Date();
  document.body.style.setProperty("--color", color);
  time.textContent = now.toLocaleTimeString([], { timeStyle: "short", hourCycle: "h23" });
  ring.style.strokeDasharray = `${seconds ? now.getSeconds() + 1 : 0} 60`;
}

function toggle() {
  const settings = usrdeck.settings;
  usrdeck.setSettings({ ...settings, seconds: !settings.seconds });
  draw();
}

usrdeck.on("settings", draw);
usrdeck.on("tap", toggle);
usrdeck.on("keydown", toggle);
setInterval(draw, 1000);
draw();
