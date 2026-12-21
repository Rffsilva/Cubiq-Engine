//! Print the Hum source the word tools write:
//! `hum_words sfx coin` or `hum_words music "calm village"`.

fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a[1].as_str() {
        "sfx" => {
            let (p, used) = voxel_audio::sfx::from_words(&a[2], 0);
            print!("{}", p.to_hum(&used.join(", ")));
        }
        _ => {
            let (spec, _) = voxel_audio::music::from_words(&a[2]);
            let c = voxel_audio::music::compose(&spec, 0).unwrap();
            print!("{}", voxel_audio::music::to_hum(&spec, &c, &a[2]));
        }
    }
}
