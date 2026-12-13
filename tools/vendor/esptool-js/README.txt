esptool-js 0.7.1, by Espressif Systems, Apache-2.0 (LICENSE).
The setup page uses it to install over USB.

bundle.js is the file of the npm package, unchanged.
Source:  https://registry.npmjs.org/esptool-js/-/esptool-js-0.7.1.tgz, package/bundle.js
Package integrity, as the npm registry gives it:
  sha512-vw1isT5ROHgpRmMG3y6B81dceeZ7O1WhF1x05qFbAlH8N0N/pOQqODzJLA+36lCbOXCw06iA4CWctyrQQ7VeSA==
SHA-256 of bundle.js:
  d6a4b0b7c9b747a7370cfa976164a962f56332d5faa7c3b45cdb95a2a8b1d456

Inside bundle.js:
- pako 2.1.0, MIT (LICENSE-pako) and zlib (LICENSE-zlib)
- atob-lite 2.0.0, MIT (LICENSE-atob-lite)
- Espressif's flasher stubs from esp-flasher-stub 1.2.2, Apache-2.0 (LICENSE)
  or MIT (LICENSE-flasher-stubs). They are part of the file, so none is fetched.

To update: take bundle.js from the new package, check the package's integrity,
and change the numbers here. tools/install.test.mjs checks the SHA-256.
