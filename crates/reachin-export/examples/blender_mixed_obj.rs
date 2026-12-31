//! Emit the same production OBJ exercised by the oriented seam regression.
#[path = "../src/obj/mixed_fixture.rs"]
mod mixed_fixture;

fn main() {
    let obj = reachin_export::obj::build_obj(&mixed_fixture::mixed_mesh());
    assert_eq!((obj.quads, obj.triangles), (1, 4));
    print!("{}", obj.text);
}
