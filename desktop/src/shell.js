// The shell's own page: the server address form, and "Can't reach Brisk". It has no bridge to the
// app: main.js reads the form and the links as navigations of this page.
'use strict';
const q = new URLSearchParams(location.search);
const offline = q.get('mode') === 'offline';
document.getElementById(offline ? 'offline' : 'setup').hidden = false;
document.getElementById('server').textContent = q.get('server');
document.getElementById('reason').textContent = q.get('reason');
document.getElementById('error').textContent = q.get('error');
const address = document.getElementById('address');
address.value = q.get('server') ?? '';
if (!offline) address.focus();
