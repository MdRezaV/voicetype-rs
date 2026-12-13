//! The post-processing pipeline of the original.

pub mod commands;
pub mod hallucination;
pub mod persian;
pub mod pipeline;
pub mod replacements;
pub mod template;
pub mod terms;

pub use pipeline::Pipeline;
