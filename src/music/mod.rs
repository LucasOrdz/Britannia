pub mod commands;

use crate::{Data, Error};

pub fn commands() -> Vec<poise::Command<Data, Error>> {
    vec![
        commands::play(),
        commands::stop(),
        commands::pause(),
        commands::resume(),
        commands::skip(),
        commands::invite(),
    ]
}
