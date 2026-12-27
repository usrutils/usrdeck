// Say whether it is true at the start, and again whenever that changes.
function look() {
  const hour = new Date().getHours();
  usrdeck.answer(hour >= 9 && hour < 17);
}

look();
setInterval(look, 10_000);
