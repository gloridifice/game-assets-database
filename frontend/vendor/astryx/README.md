# Vendored Astryx components

This project ships the compiled Meta Astryx Button, Badge and CheckboxInput, together with its published Neutral theme, reset and component styles. The application can build and run offline.

The modules originate from the sandbox distribution on the upstream `gh-pages` commit `fd36bc6f169efef699cb6bfab8a02d336fc50d9d`. Its theme header identifies Astryx core and CLI version 0.6.3. The entry points are `sandbox/assets/Button-DnTtZs-1.js`, `Badge-C0AePQeD.js` and `CheckboxInput-DAbJ5tj4.js`. The styles are the upstream `assets/astryx.css`, `assets/reset.css` and `assets/theme.css`. See [the pinned distribution](https://github.com/meta/astryx/tree/fd36bc6f169efef699cb6bfab8a02d336fc50d9d).

The compiled modules and their imported dependencies were bundled into a single ES module. The bundled copies of React, JSX runtime and React DOM were replaced by imports from the application's peer dependencies so hooks use the same React instance. The TypeScript declarations cover the component interfaces used by this application. Upstream is licensed under the MIT license included here.
