'use strict';
const address = document.getElementById('address');
const error = document.getElementById('error');
window.briskSetup.state().then((s) => {
  address.value = s.server;
  error.textContent = s.error;
});
document.querySelector('form').addEventListener('submit', async (e) => {
  e.preventDefault();
  error.textContent = '';
  error.textContent = (await window.briskSetup.save(address.value)) || '';
});
