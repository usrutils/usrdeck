const time = document.querySelector("#time");

function show() {
  time.textContent = new Date().toLocaleTimeString([], { timeStyle: "short" });
}

show();
setInterval(show, 1000);

// A press or tap changes the color.
function change() {
  document.body.style.color = `hsl(${Math.random() * 360} 80% 70%)`;
}
usrdeck.on("keydown", change);
usrdeck.on("tap", change);
