//! Teardown: the steps' `teardown` commands, run in a clone before it is
//! removed, so what its setup started (containers, databases) goes with it.

use crate::events::{Event, Reporter, timed};
use crate::repo::Clove;
use crate::steps::{StepRun, run_step};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

/// What a removal does with the teardown commands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Teardown {
    /// Run them; a failure is a warning and the removal goes on.
    #[default]
    Run,
    /// Run them; a failure keeps the clone.
    Strict,
    Skip,
}

impl Clove {
    /// Steps with a teardown command, in the order they run: last step first.
    pub fn teardown_steps(&self) -> Vec<&crate::config::Step> {
        self.config
            .steps
            .iter()
            .rev()
            .filter(|s| s.teardown.is_some())
            .collect()
    }

    /// Runs every teardown command in the clone, mounting it if needed. Each
    /// failure is reported as a warning and returned; the others still run.
    pub fn teardown(&self, name: &str, r: &dyn Reporter) -> Vec<String> {
        let steps = self.teardown_steps();
        if steps.is_empty() {
            return vec![];
        }
        let warn = |message: String| {
            r.event(Event::Warn {
                message: message.clone(),
            });
            vec![message]
        };
        let wt = match self.mount(name) {
            Ok(wt) if wt.is_dir() => wt,
            Ok(wt) => return warn(format!("teardown skipped: {} is missing", wt.display())),
            Err(e) => return warn(format!("teardown skipped: {e:#}")),
        };
        let env = self.clone_env(&wt, name);
        let mut failed = vec![];
        for step in steps {
            let Some(cmd) = &step.teardown else { continue };
            let label = format!("teardown {}", step.name);
            let res = timed(r, &mut vec![], &label, || {
                run_step(
                    r,
                    StepRun {
                        label: &label,
                        command: cmd,
                        cwd: &wt,
                        exec: self.config.exec,
                        step,
                        env: &env,
                        log: &self.logs_dir().join(format!("{name}-teardown-{}.log", step.name)),
                        cancel: None,
                    },
                )
            });
            if let Err(e) = res {
                failed.extend(warn(format!("{e:#}")));
            }
        }
        failed
    }

    /// [`Clove::teardown`] as a removal asks for it: refuses on a failure
    /// when `Strict`, before anything is removed.
    pub(super) fn teardown_for_removal(&self, name: &str, mode: Teardown, r: &dyn Reporter) -> Result<()> {
        if mode == Teardown::Skip {
            return Ok(());
        }
        let failed = self.teardown(name, r);
        if mode == Teardown::Strict && !failed.is_empty() {
            bail!(
                "teardown failed, so `{name}` is kept (`clove rm --no-teardown {name}` removes it without): {}",
                failed.join("; ")
            );
        }
        Ok(())
    }
}
