# Code from other projects

Brisk is under the [MIT License](LICENSE). The parts below come from elsewhere and keep their own terms. Packages from
crates.io and npm are not listed here; their licences are in the packages, and `cargo deny` checks the Rust ones.

## SDL

`web/src/lib/pad8bitdo.ts` is an altered port of the report layout in SDL's
[`SDL_hidapi_8bitdo.c`](https://github.com/libsdl-org/SDL/blob/main/src/joystick/hidapi/SDL_hidapi_8bitdo.c) (Zlib licence).
It is not the original software.

```
Simple DirectMedia Layer
Copyright (C) 1997-2026 Sam Lantinga <slouken@libsdl.org>

This software is provided 'as-is', without any express or implied
warranty.  In no event will the authors be held liable for any damages
arising from the use of this software.

Permission is granted to anyone to use this software for any purpose,
including commercial applications, and to alter it and redistribute it
freely, subject to the following restrictions:

1. The origin of this software must not be misrepresented; you must not
   claim that you wrote the original software. If you use this software
   in a product, an acknowledgment in the product documentation would be
   appreciated but is not required.
2. Altered source versions must be plainly marked as such, and must not be
   misrepresented as being the original software.
3. This notice may not be removed or altered from any source distribution.
```

## Sunshine

The patches in `patches/sunshine/` are derivatives of [Sunshine](https://github.com/LizardByte/Sunshine) and are under its
GPL-3.0 license.
