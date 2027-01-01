use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

use image::{Rgb, RgbImage, RgbaImage};

struct Workspace {
    root: PathBuf,
    output: PathBuf,
    config: PathBuf,
    logo: PathBuf,
}

impl Workspace {
    fn new() -> Self {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        let root = loop {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("watermarker-cli-{}-{id}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => break path,
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => panic!("cannot create test directory: {err}"),
            }
        };
        let output = root.join("out");
        let config = root.join("config.toml");
        let logo = root.join("logo.png");
        fs::create_dir(&output).unwrap();
        fs::write(&config, "").unwrap();
        RgbaImage::new(1, 1).save(&logo).unwrap();
        Self {
            root,
            output,
            config,
            logo,
        }
    }

    fn jpeg(&self, path: &str, color: [u8; 3]) -> PathBuf {
        let path = self.root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        RgbImage::from_pixel(64, 48, Rgb(color))
            .save(&path)
            .unwrap();
        path
    }

    fn run(&self, options: &[&str], inputs: &[&Path]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_watermarker"))
            .arg("-c")
            .arg(&self.config)
            .arg("-l")
            .arg(&self.logo)
            .arg("-o")
            .arg(&self.output)
            .args(options)
            .args(inputs)
            .output()
            .unwrap()
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn success(result: Output) {
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn resolution_uses_cli_then_config_then_hd() {
    let work = Workspace::new();
    let input = work.jpeg("input.jpg", [80, 80, 80]);
    let output = work.output.join("input.jpg");
    let cases = [
        (
            "[output]\nresolution = \"160x120\"",
            &["-r", "96x72"][..],
            (96, 72),
        ),
        ("[output]\nresolution = \"160x120\"", &[][..], (160, 120)),
        ("[output]", &[][..], (1109, 831)),
    ];
    for (config, options, size) in cases {
        fs::write(&work.config, config).unwrap();
        success(work.run(options, &[&input]));
        assert_eq!(image::image_dimensions(&output).unwrap(), size);
        fs::remove_file(&output).unwrap();
    }
}

#[test]
fn zero_resolution_is_rejected_before_output() {
    let work = Workspace::new();
    let input = work.jpeg("input.jpg", [80, 80, 80]);
    for value in ["0x120", "160x0"] {
        fs::write(&work.config, "").unwrap();
        let cli = work.run(&["-r", value], &[&input]);
        fs::write(&work.config, format!("[output]\nresolution = \"{value}\"")).unwrap();
        let config = work.run(&[], &[&input]);
        for result in [cli, config] {
            assert!(!result.status.success());
            assert!(String::from_utf8_lossy(&result.stderr).contains("1以上"));
            assert_eq!(fs::read_dir(&work.output).unwrap().count(), 0);
        }
    }
}

#[test]
fn output_uses_baseline_jpeg() {
    let work = Workspace::new();
    let input = work.jpeg("input.jpg", [80, 80, 80]);
    success(work.run(&["-r", "HD"], &[&input]));
    let output = fs::read(work.output.join("input.jpg")).unwrap();
    assert!(output.windows(2).any(|marker| marker == [0xff, 0xc0]));
    assert!(!output.windows(2).any(|marker| marker == [0xff, 0xc2]));
}

#[test]
fn exif_orientation_is_optional_and_rotation_still_works() {
    let work = Workspace::new();
    let bare = work.jpeg("bare.jpg", [80, 80, 80]);
    let rotated = work.root.join("rotated.jpg");
    let jpeg = fs::read(&bare).unwrap();
    let orientation = b"Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
    let length = (orientation.len() as u16 + 2).to_be_bytes();
    fs::write(
        &rotated,
        [&jpeg[..2], &[0xff, 0xe1], &length, orientation, &jpeg[2..]].concat(),
    )
    .unwrap();

    success(work.run(&["-r", "64x48"], &[&bare, &rotated]));
    assert_eq!(
        image::image_dimensions(work.output.join("bare.jpg")).unwrap(),
        (64, 48)
    );
    assert_eq!(
        image::image_dimensions(work.output.join("rotated.jpg")).unwrap(),
        (48, 64)
    );
}

#[test]
fn output_collision_is_detected_before_writes_and_force_uses_the_later_input() {
    let work = Workspace::new();
    let first = work.jpeg("first/same.jpg", [255, 0, 0]);
    let second = work.jpeg("second/same.jpg", [0, 255, 0]);
    let other = work.jpeg("other.jpg", [0, 0, 255]);
    let output = work.output.join("same.jpg");
    let inputs = [&*other, first.parent().unwrap(), &*second];

    let result = work.run(&["-r", "64x48"], &inputs);
    assert!(!result.status.success());
    let error = String::from_utf8_lossy(&result.stderr);
    for path in [&first, &second, &output] {
        assert!(error.contains(path.to_str().unwrap()), "{error}");
    }
    assert_eq!(fs::read_dir(&work.output).unwrap().count(), 0);

    success(work.run(&["-r", "64x48", "--force"], &inputs));
    let [red, green, _] = image::open(&output).unwrap().to_rgb8().get_pixel(0, 0).0;
    assert!(green > 200 && red < 30);
    let existing = fs::read(&output).unwrap();
    success(work.run(&["-r", "64x48"], &[&first]));
    assert_eq!(fs::read(&output).unwrap(), existing);
}

#[test]
fn distinct_same_named_input_paths_collide_even_if_hard_linked() {
    let work = Workspace::new();
    let first = work.jpeg("first/same.jpg", [255, 0, 0]);
    let second = work.root.join("second/same.jpg");
    fs::create_dir(second.parent().unwrap()).unwrap();
    fs::hard_link(&first, &second).unwrap();

    let result = work.run(&["-r", "64x48"], &[&first, &second]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("output collision"));
    assert_eq!(fs::read_dir(&work.output).unwrap().count(), 0);
}

#[test]
fn hard_link_to_another_input_is_protected_for_the_entire_batch() {
    let work = Workspace::new();
    let original = work.jpeg("first/same.jpg", [255, 0, 0]);
    let later = work.jpeg("second/later.jpg", [0, 255, 0]);
    let other = work.jpeg("other.jpg", [0, 0, 255]);
    let alias = work.output.join("same.jpg");
    fs::hard_link(&later, &alias).unwrap();
    let before = fs::read(&later).unwrap();

    for options in [&["-r", "64x48"][..], &["-r", "64x48", "--force"][..]] {
        let result = work.run(options, &[&other, &original, &later]);
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("refers to input"));
        assert_eq!(fs::read(&later).unwrap(), before);
        assert_eq!(fs::read(&alias).unwrap(), before);
        assert!(!work.output.join("other.jpg").exists());
    }
}

#[test]
fn input_at_the_output_path_is_protected_even_with_force() {
    let work = Workspace::new();
    let input = work.jpeg("out/same.jpg", [255, 0, 0]);
    let alias = work.output.join("../out/same.jpg");
    let before = fs::read(&input).unwrap();
    for path in [&input, &alias] {
        for options in [&["-r", "64x48"][..], &["-r", "64x48", "--force"][..]] {
            let result = work.run(options, &[path]);
            assert!(!result.status.success());
            assert!(String::from_utf8_lossy(&result.stderr).contains("refers to input"));
            assert_eq!(fs::read(&input).unwrap(), before);
        }
    }
}

#[cfg(unix)]
#[test]
fn symlink_output_to_an_input_is_protected_even_with_force() {
    let work = Workspace::new();
    let input = work.jpeg("source/same.jpg", [255, 0, 0]);
    let alias = work.output.join("same.jpg");
    std::os::unix::fs::symlink(&input, &alias).unwrap();
    let before = fs::read(&input).unwrap();
    for options in [&["-r", "64x48"][..], &["-r", "64x48", "--force"][..]] {
        let result = work.run(options, &[&input]);
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("refers to input"));
        assert_eq!(fs::read(&input).unwrap(), before);
        assert_eq!(fs::read_link(&alias).unwrap(), input);
    }
}
