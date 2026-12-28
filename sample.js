'use strict';
const movie = document.querySelector('video');
document.querySelectorAll('a[href="#film"]').forEach(link => link.addEventListener('click', (event) => {
  if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
  event.preventDefault();
  location.hash = 'film';
  movie.focus({preventScroll:true});
  movie.scrollIntoView({block:'center'});
  if (movie.ended) movie.currentTime = 0;
  movie.play().catch(() => {
    document.querySelector('#video-help').hidden = false;
  });
}));
const choices = Array.from(document.querySelectorAll('.pick'));
const statusLine = document.querySelector('#result');
const originalHint = statusLine.textContent;
const implementations = [function explicit(qty) { if (qty === null) return 1; if (qty === undefined) return 1; return qty; }, function compact(qty) { return qty ?? 1; }];
function showChoice(index) {
  choices.forEach((control, i) => {
    const selected = i === index;
    control.setAttribute('aria-pressed', String(selected));
    control.querySelector('.choose').textContent = (selected ? 'Kept ' : 'Keep ') + (i === 0 ? 'A' : 'B');
  });
  document.querySelector('.post').hidden = index === -1;
  if (index === -1) { statusLine.textContent = originalHint; return; }
  const numbers = [0, null, undefined, 3].map(implementations[index]);
  const passed = numbers.every((value,i) => value === [0,1,1,3][i]);
  const title = document.createElement('strong');
  title.textContent = (index === 0 ? 'A' : 'B') + (passed ? ' passes all four checks. ' : ' failed a check. ');
  statusLine.replaceChildren(title, document.createTextNode('0 → ' + numbers[0] + '   ·   null → ' + numbers[1] + '   ·   undefined → ' + numbers[2] + '   ·   3 → ' + numbers[3]));
}
choices.forEach((control, i) => control.addEventListener('click', () => showChoice(i)));
document.querySelector('#reset').addEventListener('click', () => showChoice(-1));
movie.addEventListener('error', () => { document.querySelector('#video-help').hidden = false; });
if (movie.error) document.querySelector('#video-help').hidden = false;
