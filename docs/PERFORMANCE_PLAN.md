# Performance plan for the Wii U port

Status: the port runs but is far below real time on a Wii U. Real time needs about 50 video frames per second (PAL) or 60 (NTSC). The estimate for the current build, from Cemu timings and from desktop CPU time, is roughly 5 to 25 frames per second depending on the scene. Nothing here has been measured on a console yet; the app writes `perf.log` to the SD card to change that.

## Where the time goes

Desktop profile of Banjo-Kazooie, share of the time the emulator is busy (an approximation for the console, where the software renderer should weigh more because there is no SIMD):

| Part | Share |
| --- | --- |
| Software RDP (texture sampling 15 percent, combiner 10 percent, the rest rasterising and blending) | about 40 percent |
| RSP interpreter and vector unit | about 18 percent |
| Emulated CPU, events, caches | about 20 percent |
| Showing the frame, VI scanout, other | the rest |

Profile in the mode the Wii U uses (`scalar-simd`, no SIMD), same game, measured with `sample` on the desktop, share of the emulator's own CPU time: RSP 41 percent (the vector unit alone is about 25, because every SSE operation is emulated with scalar loops), software RDP 35 percent, emulated CPU 11 percent, events and caches 8 percent. So on the console the RSP weighs more than the table above suggests, and a high level RSP (option 4) or a native vector path for PowerPC matters more than the first estimate said. Texture sampling is the largest single RDP function. Skipping the shuffle when the vector element is 0 or 1 gave no measurable gain (2241 and 2308 frames in 30 seconds against 2270), so small tweaks to the vector unit are not the way.

Done already: per pixel work removed from showing frames (about 2.4 times faster in Cemu on early frames), idle menu redraws removed, combiner decoded once per primitive.

## Options, in the order a decision would make sense

Gains are estimates, not measurements. They do not add up, because each one changes the share of the others.

1. **Move the RDP to another core.** The console has three cores and one is used. The core already calls RDRAM sync hooks for this (the parallel-rdp design). Needs a command queue and a tracker of which RDRAM ranges the RDP reads and writes (colour image, Z image, textures), because the CPU hooks run on every 4 byte access. Gain: up to about 1.5 to 1.8 times if the RDP is 40 percent of the time. Risk: data races. A divergence shows up in the state hash, which already makes this testable.
2. **Draw with the GPU (GX2).** The Wii U GPU could rasterise the RDP triangles, which would remove most of the 40 percent and lift the resolution limit. It means a shader based RDP (the parallel-rdp approach, without Vulkan) and a way to run the combiner and blender per pixel. Gain: the RDP share goes to nearly zero. Risk: large, needs a GX2 binding that is not yet used here, and cannot be validated without a console or a Cemu GPU run.
3. **Automatic frame skip of drawing.** When behind, skip rasterising some frames (state commands still run). Gain: up to the RDP share on skipped frames. Risk: games that read the frame buffer back glitch. Cheap to try.
4. **High level RSP for the graphics microcode.** Run the display list directly instead of interpreting the RSP, for the common microcodes. Gain: up to the RSP share (about 18 percent) plus the vector unit. Risk: per microcode, many variants, and gopher64 is built around low level emulation.
5. **Dynamic recompiler for the emulated CPU (VR4300 to PowerPC).** The standard way to get several times the speed of an interpreter. Gain: the 20 percent CPU share shrinks several times, but the CPU share is not the largest part. Risk: very large, needs executable memory on Cafe OS, and it is hard to validate without a console.
6. **Smaller items.** A decoded texture cache (about 8 percent on the desktop), specialised combiner paths (a few percent), disabling cache and event accuracy where it does not change results.

## Honest conclusion

No single item reaches full speed. Items 1, 2 and 3 together attack the largest share, and a realistic target is a few times the current speed, not a guaranteed 50 frames per second. The first useful step is real data: `perf.log` from a console run shows which of these matters. Until then the port stays labelled as a technical preview.
