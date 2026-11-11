//! Cost of the paths a user actually waits on: encoding a frame for a key
//! and encoding the whole panel. The USB itself is measured separately
//! (`cargo run -p streamdock-probe -- bench`), because benchmark counts are
//! not comparable against a physical device.
//!
//! `Lanczos3` is the expensive part of `image_util::prepare_for_panel`, so the
//! sources here bracket the realistic cases: a still photo at its native size,
//! and a large image that actually needs to be resampled down.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use image::{DynamicImage, Rgb, RgbImage};
use streamdock_core::{image_util, Model, PanelSize, MODEL_293SV3};

/// Channel value in 0..=255 by construction: the modulo keeps the cast honest.
fn pixel(value: u32) -> u8 {
    u8::try_from(value % 256).unwrap_or(0)
}

fn flat(size: u32) -> DynamicImage {
    DynamicImage::ImageRgb8(RgbImage::from_pixel(size, size, Rgb([30, 40, 50])))
}

fn gradients(size: u32) -> DynamicImage {
    DynamicImage::ImageRgb8(RgbImage::from_fn(size, size, |x, y| {
        Rgb([pixel(x), pixel(y), pixel(x + y)])
    }))
}

/// A large frame: the `resize_exact` path dominates, as it does for an
/// imported photo or a GIF frame decoded at its original size.
fn large() -> DynamicImage {
    gradients(512)
}

fn bench_frame_encoding(c: &mut Criterion) {
    let model = MODEL_293SV3;
    let main = model.image_size(0);
    let side = model.image_size(15);
    let (Some(main), Some(side)) = (main, side) else {
        panic!("the 293SV3 geometry is a compiled constant and covers 0 and 15");
    };

    let mut group = c.benchmark_group("encode_one_frame");

    group.bench_function("95x95 flat", |b| {
        let frame = flat(95);
        b.iter(|| image_util::encode_for_device(black_box(&frame), main));
    });
    group.bench_function("95x95 gradients (native size)", |b| {
        let frame = gradients(95);
        b.iter(|| image_util::encode_for_device(black_box(&frame), main));
    });
    group.bench_function("80x80 side cell", |b| {
        let frame = gradients(80);
        b.iter(|| image_util::encode_for_device(black_box(&frame), side));
    });
    group.bench_function("512x512 gradients (resampled)", |b| {
        let frame = large();
        b.iter(|| image_util::encode_for_device(black_box(&frame), main));
    });

    group.finish();
}

/// The whole-panel frame: 15 main keys and 3 status cells.
///
/// Serial and parallel are measured side by side because `paint_panel` uses
/// the parallel path (`encode_many`), so a serial-only bench would time a path
/// no caller runs and hide a regression in the one that matters.
fn bench_panel_frame(c: &mut Criterion) {
    let mut group = c.benchmark_group("encode_full_panel");
    let frames: Vec<(DynamicImage, PanelSize)> = MODEL_293SV3
        .cells()
        .map(|cell| (gradients(cell.size.width), cell.size))
        .collect();

    group.bench_function("18 keys, native sizes, serial", |b| {
        b.iter(|| {
            frames
                .iter()
                .map(|(frame, size)| image_util::encode_for_device(black_box(frame), *size))
                .collect::<Result<Vec<_>, _>>()
        });
    });

    // The production path: `paint_panel` hands the batch to `encode_many`.
    let borrowed: Vec<(&DynamicImage, PanelSize)> =
        frames.iter().map(|(frame, size)| (frame, *size)).collect();
    group.bench_function("18 keys, native sizes, parallel (paint_panel)", |b| {
        b.iter(|| image_util::encode_many(black_box(&borrowed)));
    });

    group.finish();
}

/// Model lookups run once per cell edit or paint loop iteration; a regression
/// here would otherwise hide behind the encoder's cost.
fn bench_model_lookups(c: &mut Criterion) {
    let model: Model = MODEL_293SV3;
    let mut group = c.benchmark_group("model_lookup");
    group.bench_function("cell(14)", |b| {
        b.iter(|| model.cell(black_box(14)));
    });
    group.bench_function("image_size(17)", |b| {
        b.iter(|| model.image_size(black_box(17)));
    });
    group.bench_function("logical_from_input(13)", |b| {
        b.iter(|| model.logical_from_input(black_box(13)));
    });
    group.bench_function("cells() over 18 controls", |b| {
        b.iter(|| model.cells().map(|cell| cell.output_id).sum::<u8>());
    });
    group.finish();
}

criterion_group!(
    benches,
    bench_frame_encoding,
    bench_panel_frame,
    bench_model_lookups
);
criterion_main!(benches);
