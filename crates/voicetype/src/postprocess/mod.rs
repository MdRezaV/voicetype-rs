//! The post-processing pipeline of the original.

pub mod commands;
pub mod hallucination;
pub mod persian;
pub mod pipeline;
pub mod replacements;
pub mod terms;
pub mod template;

pub use pipeline::Pipeline;
