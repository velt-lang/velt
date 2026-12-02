//! Math on structs of floats reaches LLVM as vector operations (#4167): the release IR of
//! `Vec3.add` is one `fadd` of a `<2 x double>` (and one of the third lane), and of an
//! eight-lane struct's `mul` register-wide `fmul`s of `<2 x double>` (`<4 x double>` with AVX),
//! so the vector code no longer depends on
//! LLVM's SLP vectorizer finding it (velt_codegen_llvm `function::lanes`).

mod no_window;
mod test_dir;

/// The release LLVM IR of `src`, compiled as `main.velt`.
fn release_ir(src: &str) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--release", "--emit", "llvm"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// `Vec3.add` on values read from an array, summed in a loop the optimizer can't fold.
const VEC3: &str = "struct Vec3 {
  x: f64;
  y: f64;
  z: f64;

  add(o: Vec3): Vec3 {
    return { x: this.x + o.x, y: this.y + o.y, z: this.z + o.z };
  }
}

function main() {
  const vs: Vec3[] = [];
  for (let i = 0; i < 100; i++) {
    vs.push({ x: i as f64, y: (i * 2) as f64, z: (i * 3) as f64 });
  }
  let sum: Vec3 = { x: 0.0, y: 0.0, z: 0.0 };
  for (const v of vs) {
    sum = sum.add(v);
  }
  console.log(sum.x, sum.y, sum.z);
}
";

/// An eight-lane struct's `mul`, as in mandelbrot's `main_opt`.
const LANES8: &str = "struct F64x8 {
  l0: f64;
  l1: f64;
  l2: f64;
  l3: f64;
  l4: f64;
  l5: f64;
  l6: f64;
  l7: f64;

  mul(o: F64x8): F64x8 {
    return {
      l0: this.l0 * o.l0,
      l1: this.l1 * o.l1,
      l2: this.l2 * o.l2,
      l3: this.l3 * o.l3,
      l4: this.l4 * o.l4,
      l5: this.l5 * o.l5,
      l6: this.l6 * o.l6,
      l7: this.l7 * o.l7,
    };
  }
}

function main() {
  const xs: F64x8[] = [];
  for (let i = 0; i < 10; i++) {
    const x = i as f64;
    xs.push({ l0: x, l1: x, l2: x, l3: x, l4: x, l5: x, l6: x, l7: x });
  }
  let p: F64x8 = { l0: 1.0, l1: 1.0, l2: 1.0, l3: 1.0, l4: 1.0, l5: 1.0, l6: 1.0, l7: 1.0 };
  for (const x of xs) {
    p = p.mul(x);
  }
  console.log(p.l0, p.l1, p.l2, p.l3, p.l4, p.l5, p.l6, p.l7);
}
";

#[test]
fn vec3_add_is_a_vector_add() {
    let ir = release_ir(VEC3);
    assert!(ir.contains("fadd <2 x double>"), "no vector add in\n{ir}");
}

#[test]
fn eight_lane_mul_is_a_vector_mul() {
    let ir = release_ir(LANES8);
    assert!(
        ir.contains("fmul <2 x double>") || ir.contains("fmul <4 x double>"),
        "no vector multiply in\n{ir}"
    );
}

/// The struct math goldens with AVX, where dot products are one vector multiply (on x86-64's
/// default CPU they are scalar), on CPUs that have what `x86-64-v3` asks for.
#[cfg(target_arch = "x86_64")]
#[test]
fn the_goldens_with_avx_print_the_same() {
    if !(std::is_x86_feature_detected!("avx2")
        && std::is_x86_feature_detected!("fma")
        && std::is_x86_feature_detected!("bmi2")
        && std::is_x86_feature_detected!("lzcnt")
        && std::is_x86_feature_detected!("movbe")
        && std::is_x86_feature_detected!("f16c"))
    {
        return;
    }
    let golden = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/lang");
    for name in [
        "struct_float_lanes",
        "struct_float_lanes_calls",
        "struct_float_lanes_shapes",
        "struct_float_lanes_dots",
    ] {
        let dir = test_dir::TestDir::new();
        let src = golden.join(format!("{name}.velt"));
        let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["run", "--release", "--cpu", "x86-64-v3"])
            .arg(&src)
            .current_dir(dir.path())
            .output()
            .unwrap();
        let expected = std::fs::read_to_string(golden.join(format!("{name}.out"))).unwrap();
        let printed = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
        assert_eq!(
            printed,
            expected.replace("\r\n", "\n"),
            "{name}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
