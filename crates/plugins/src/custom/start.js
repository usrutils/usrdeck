const time = document.querySelector("#time");
let look = { locale: [], accent: "white" };

function show() {
  time.textContent = new Date().toLocaleTimeString(look.locale, { timeStyle: "short" });
}

show();
setInterval(show, 1000);

// The language and the color of the deck.
usrdeck.look().then((answer) => {
  look = answer;
  show();
});

// A press or tap changes the color.
let isColored = false;
function change() {
  isColored = !isColored;
  time.style.color = isColored ? look.accent : "white";
}
usrdeck.on("keydown", change);
usrdeck.on("tap", change);
