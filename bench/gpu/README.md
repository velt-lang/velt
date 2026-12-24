# The graphics card against the processor

`compare.velt` runs `@gpu` functions (velt/gpu) on the processor with random input and writes for each
a line of JSON: what `gpuCode` gives, the arrays before and after. `card.py` runs the same text on a
Vulkan device, with buffers, uniform block and entry point made from the description alone, as a
library would, and compares the results.

    velt run bench/gpu/compare.velt > jobs.txt
    python card.py jobs.txt -v     # needs `pip install wgpu numpy` and a Vulkan driver

Mesa's software Vulkan (llvmpipe; `mesa-vulkan-drivers` on Ubuntu) is one, so no graphics card is needed.
Whole numbers must be the same. `f32` results may differ by 0.001, and a job may allow for a few
elements that took another way.

`programs.py` writes random functions over whole numbers in place of `compare.velt`: declarations,
loops, `switch`, nested expressions, and helpers that write to a buffer in the middle of one.

    python programs.py 1 20 > bench/gpu/random.velt
    velt run bench/gpu/random.velt > jobs.txt && python card.py jobs.txt

With `loop` behind the two numbers each function has an ordinary loop in place of an `@index`.

`tint.mjs` compiles the same texts, or those of the goldens, with Chromium's WebGPU, whose compiler is
stricter than naga, which the tests use:

    node tint.mjs jobs.txt ../../tests/golden/std/gpu_*.out
