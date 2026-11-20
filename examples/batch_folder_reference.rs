//! Runs a folder batch for python/tests/test_batch_folder_reference.py to compare with Pillow doing the same steps.
//! Usage: `cargo run --example batch_folder_reference -- IN_DIR OUT_DIR`.
//!
//! Every file under IN_DIR (subfolders kept) goes through AutoOrient, Resize LongEdge 40 (Lanczos 3) and Invert,
//! on stored values as Pillow works, and is written to OUT_DIR as PNG. The run uses all threads, three items in
//! flight and a small memory budget; its report summary is printed.

use brightkiln::imaging::adjust::AdjustOptions;
use brightkiln::imaging::batch::{
    Batch, FolderInput, Input, Output, OutputFolder, OutputFormat, Pipeline, RunOptions, Size, Step,
};
use brightkiln::imaging::filter::{FilterOptions, Light};
use brightkiln::imaging::resample::{Resize, Sampler};
use brightkiln::imaging::EncodeOptions;

fn main() {
    let mut args = std::env::args().skip(1);
    let (input, out) = match (args.next(), args.next()) {
        (Some(i), Some(o)) => (i, o),
        _ => {
            eprintln!("usage: batch_folder_reference IN_DIR OUT_DIR");
            std::process::exit(2);
        }
    };
    let stored = FilterOptions { light: Light::Stored, ..FilterOptions::default() };
    let pipeline = Pipeline::new()
        .then(Step::AutoOrient)
        .then(Step::Resize {
            size: Size::LongEdge(40),
            only_shrink: false,
            options: Resize { sampler: Sampler::Lanczos3, base: stored, ..Default::default() },
        })
        .then(Step::Invert(AdjustOptions { light: Light::Stored, ..AdjustOptions::default() }));
    let folder = OutputFolder { keep_structure: true, ..OutputFolder::new(&out) };
    let mut batch = Batch {
        format: OutputFormat::Fixed(EncodeOptions::Png(Default::default())),
        ..Batch::new(pipeline, Output::Folder(folder))
    };
    batch.inputs.push(Input::Folder(FolderInput { recursive: true, ..FolderInput::new(&input) }));
    let report = batch.run(&RunOptions { threads: 0, in_flight: 3, max_in_flight_bytes: 40_000, ..Default::default() });
    println!("{}", report.summary());
    if report.totals.failed > 0 || report.error.is_some() {
        for i in &report.items {
            println!("{} {:?}", i.name, i.status);
        }
        std::process::exit(1);
    }
}
