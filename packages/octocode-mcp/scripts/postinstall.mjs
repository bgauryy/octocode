#!/usr/bin/env node
// The package's postinstall: run the bundled installer (dist/install.js). A
// source checkout installs its dependencies before anything is built, so
// without dist/install.js there is nothing to do.
import { existsSync } from 'node:fs';

const installer = new URL('../dist/install.js', import.meta.url);
if (existsSync(installer)) await import(installer.href);
