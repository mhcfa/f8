pub mod descriptive;
pub mod normal;

use std::sync::Arc;

pub use descriptive::{MedianFunction, PercentileIncFunction, StdevSFunction};
pub use normal::{NormSDistFunction, NormSInvFunction};

use crate::functions::registry::FunctionRegistry;

/// Registers all standard statistical and distribution functions into the registry.
pub fn register(registry: &mut FunctionRegistry) {
    registry.register(Arc::new(MedianFunction));
    registry.register(Arc::new(StdevSFunction));
    registry.register(Arc::new(PercentileIncFunction));
    registry.register(Arc::new(NormSDistFunction));
    registry.register(Arc::new(NormSInvFunction));
}
