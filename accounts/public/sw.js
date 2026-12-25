'use strict';

// No cache or offline send queue. Only the public entry page receives an
// offline fallback. API calls and all other fetches pass through untouched.
self.addEventListener('fetch', event => {
  const request = event.request;
  if (request.mode !== 'navigate' || request.method !== 'GET' ||
      request.url !== self.location.origin + '/') return;
  event.respondWith(fetch(request, {cache: 'no-store'}).catch(() => new Response(
    '<!doctype html><html lang="ru"><meta charset="utf-8">' +
    '<meta name="viewport" content="width=device-width, initial-scale=1">' +
    '<meta name="color-scheme" content="dark light"><title>Takt</title>' +
    '<main><h1>Takt</h1><p>Нет связи с сервером. Проверьте подключение к сети.</p>' +
    '<a href="/">Повторить подключение</a></main></html>', {
      status: 503,
      headers: {'Content-Type':'text/html; charset=utf-8', 'Cache-Control':'no-store',
        'Content-Security-Policy':"default-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
        'Referrer-Policy':'no-referrer', 'X-Content-Type-Options':'nosniff'}
    })));
});
