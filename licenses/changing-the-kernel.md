# EKCAD and Open CASCADE Technology

EKCAD makes its solids with Open CASCADE Technology 8.0.2 (OCCT), copyright OPEN CASCADE SAS. OCCT is free software under the GNU Lesser General Public License, version 2.1, with the Open CASCADE exception, version 1.0. Both texts are beside this file.

- OCCT's source: <https://github.com/Open-Cascade-SAS/OCCT/tree/V8_0_2>
- The changes made to it: `vendor/cadrum/patches` and `vendor/cadrum/build.rs` in EKCAD's source
- EKCAD's source: <https://github.com/EklabDev/EKCAD>

You may change OCCT and use EKCAD with your version of it, and take EKCAD apart to find mistakes in those changes. Whatever EKCAD's own license says does not limit this.

## Building EKCAD with a changed OCCT

1. Get EKCAD's source and build it once with `npm run build`. This puts OCCT in `target/occt-8_0_2_rev0-aarch64_apple_darwin`: static libraries in `lib`, headers in `include`, and the source files that were changed for EKCAD in `OCCT-8_0_2`.
2. Get the source of OCCT 8.0.2, copy those changed files over it, and make your own changes.
3. Build it as static libraries. The options are those in `occt_from_source` in `vendor/cadrum/build.rs`; the ones that matter are:

   ```bash
   cmake -S OCCT -B build -DCMAKE_BUILD_TYPE=Release -DBUILD_LIBRARY_TYPE=Static -DCMAKE_INSTALL_PREFIX="$PWD/occt" -DUSE_FREETYPE=OFF -DUSE_TK=OFF -DUSE_TCL=OFF -DUSE_XLIB=OFF -DUSE_OPENGL=OFF -DBUILD_MODULE_Visualization=OFF -DBUILD_MODULE_ApplicationFramework=OFF -DBUILD_MODULE_Draw=OFF && cmake --build build --parallel --target install
   ```

4. Copy the folder from step 1 to a place of your own, and put your `lib` and `include` in it.
5. Build EKCAD with it: `OCCT_ROOT=/path/to/that/folder npm run build`.
