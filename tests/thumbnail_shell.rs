#![cfg(all(windows, feature = "gui"))]
use atom_image_viewer::{
    privacy::PrivacySnapshot,
    thumbnails::{Ready, Worker},
};
use eframe::egui;
use image::{ImageBuffer, Rgb, Rgba};
use std::{
    path::PathBuf,
    sync::{Arc, RwLock},
    time::{Duration, Instant},
};

fn receive(worker: &mut Worker, generation: u64) -> Ready {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(ready) = worker.poll() {
            assert_eq!(ready.generation, generation);
            return ready;
        }
        assert!(Instant::now() < deadline, "thumbnail worker timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
}
#[test]
#[ignore = "Windows Shell integration smoke test; run explicitly on an interactive Windows machine"]
fn shell_thumbnails_and_generation_cancellation() {
    let dir = tempfile::tempdir().unwrap();
    let jpeg: PathBuf = dir.path().join("red.jpg");
    let png: PathBuf = dir.path().join("green-alpha.png");
    ImageBuffer::from_pixel(120, 60, Rgb([220u8, 30, 10]))
        .save(&jpeg)
        .unwrap();
    ImageBuffer::from_pixel(60, 120, Rgba([10u8, 220, 20, 128]))
        .save(&png)
        .unwrap();
    let policy = Arc::new(RwLock::new(PrivacySnapshot {
        canonical_locations: Default::default(),
        epoch: 0,
        folders: vec![],
        unlocked: false,
    }));
    let mut worker = Worker::new(egui::Context::default(), policy);
    worker.request(1, vec![(jpeg.clone(), 48)]);
    let image = receive(&mut worker, 1).image.unwrap();
    assert!(image.size[0] <= 48 && image.size[1] <= 48 && image.size[0] > image.size[1]);
    assert!(image.pixels[0].r() > image.pixels[0].g());
    // A repeat is valid whether the Shell cache actually retained the first extraction or not.
    worker.request(2, vec![(jpeg.clone(), 48)]);
    assert!(receive(&mut worker, 2).image.is_ok());
    worker.request(3, vec![(jpeg, 48)]);
    worker.request(4, vec![(png.clone(), 48)]);
    let ready = receive(&mut worker, 4);
    assert_eq!(ready.path, png);
    let image = ready.image.unwrap();
    assert!(image.size[0] <= 48 && image.size[1] <= 48 && image.size[1] > image.size[0]);
    assert!(image.pixels[0].g() > image.pixels[0].r());
}
