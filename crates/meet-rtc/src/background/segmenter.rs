//! Tells people from what is behind them.

use std::sync::Arc;

use tract_onnx::prelude::*;

use super::BackgroundError;
use super::plane::{HEIGHT, Plane, WIDTH};

static MODEL: &[u8] = include_bytes!("../../assets/selfie_segmentation_landscape.onnx");

/// `MediaPipe`'s selfie segmentation, which is small enough for a CPU.
pub struct Segmenter {
    model: Arc<TypedRunnableModel>,
}

impl Segmenter {
    pub fn load() -> Result<Self, BackgroundError> {
        let load = || {
            tract_onnx::onnx()
                // It declares shapes with a symbolic batch size, which conflicts
                // with the fixed one below.
                .with_ignore_value_info(true)
                .model_for_read(&mut &*MODEL)?
                .with_output_fact(0, InferenceFact::default())?
                .with_input_fact(0, f32::fact([1, 3, HEIGHT, WIDTH]).into())?
                .into_optimized()?
                .into_runnable()
        };
        load()
            .map(|model| Self { model })
            .map_err(|err| failed(&err))
    }

    /// How likely each cell shows a person, from 0 to 1. Takes red, green and
    /// blue in the same range.
    pub fn run(&self, colors: &[Plane; 3]) -> Result<Plane, BackgroundError> {
        let run = || {
            let input = Tensor::from_shape(&[1, 3, HEIGHT, WIDTH], &colors.concat())?;
            let output = self.model.run(tvec!(input.into()))?;
            let view = output[0].to_plain_array_view::<f32>()?;
            TractResult::Ok(view.iter().copied().collect::<Plane>())
        };
        run().map_err(|err| failed(&err))
    }
}

fn failed(error: &TractError) -> BackgroundError {
    BackgroundError::Segmentation(format!("{error:#}"))
}
