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
const originalHint = 'Select a fix to test zero, missing values and a cart with three items.';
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
const reset = document.querySelector('#reset');
reset.addEventListener('click', () => showChoice(-1));
showChoice(-1);
for (const button of [...choices, reset]) button.disabled = false;
movie.addEventListener('error', () => { document.querySelector('#video-help').hidden = false; });
if (movie.error) document.querySelector('#video-help').hidden = false;

for (const row of document.querySelectorAll('.copy')) {
  const button = row.querySelector('button');
  const source = document.getElementById(button.getAttribute('aria-controls'));
  const feedback = row.querySelector('[role="status"]');
  row.hidden = false;
  button.addEventListener('click', async () => {
    for (const result of document.querySelectorAll('.copy [role="status"]')) result.textContent = '';
    try {
      await navigator.clipboard.writeText(source.textContent);
      feedback.textContent = 'Copied';
    } catch {
      const selection = window.getSelection();
      selection?.selectAllChildren(source);
      feedback.textContent = selection?.toString() ? 'Text selected. Use Copy on your device.' : 'Select the text above and copy it manually.';
    }
  });
}
