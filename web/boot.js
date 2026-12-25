// SPDX-License-Identifier: MIT
// Loads the page's module (rc-web), for the page and for its worker.
import init, { start } from './rc_web.js';

await init();
start();
