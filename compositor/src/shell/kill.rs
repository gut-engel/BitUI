//! The RED window control: force-kill an application's whole process scope.
//!
//! This is the one control that can lose the user's unsaved work, so it is
//! deliberately the most careful code in the compositor:
//!
//! * the target is *resolved and vetted* ([`crate::process::classify`]) before
//!   any signal is sent, and anything broader than one application is refused;
//! * SIGTERM comes first, so an application that handles it can still exit
//!   cleanly and save;
//! * SIGKILL follows only after a grace period, and only to what is left;
//! * confirmation is on by default, and the dialog is told the truth about
//!   what will be killed, including when BitUI had to fall back to a narrower
//!   target than the full scope.

use std::time::Duration;

use smithay::desktop::Window;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::wayland::seat::WaylandFocus;
use rustix::process::Signal;

use crate::process::{self, KillTarget};
use crate::state::BitUiState;

/// What a force-kill would do, worked out before anything is signalled.
#[derive(Debug, Clone)]
pub struct KillPlan {
    pub target: KillTarget,
    /// The scope named precisely — unit names, process-group ids — for the log.
    pub description: String,
    /// The same scope in the words the confirmation dialog shows.
    pub summary: String,
    /// Set when BitUI could not use the application's full cgroup and fell
    /// back to something narrower. The user deserves to know, because
    /// background helpers may survive.
    pub caveat: Option<&'static str>,
    pub pid: u32,
}

impl BitUiState {
    /// The PID of the client that owns this window, from the Wayland socket's
    /// peer credentials. This is the kernel's word for who is on the other end
    /// of the socket, not something the client can claim.
    pub fn window_pid(&self, window: &Window) -> Option<u32> {
        let surface = window.wl_surface()?;
        let client = smithay::reexports::wayland_server::Resource::client(&*surface)?;
        let credentials = client.get_credentials(&self.display_handle).ok()?;
        Some(credentials.pid as u32)
    }

    /// Work out what force-killing a window would terminate, without doing it.
    pub fn plan_force_kill(&self, window: &Window) -> Option<KillPlan> {
        let pid = self.window_pid(window)?;
        let (target, caveat) = process::resolve_target(pid);
        Some(KillPlan {
            description: process::describe(&target),
            summary: process::describe_for_user(&target),
            target,
            caveat,
            pid,
        })
    }

    /// RED was activated: confirm first if configured to, then kill.
    ///
    /// Confirmation is on by default because force-kill loses unsaved work,
    /// and the dialog is told what will actually be terminated — including
    /// when BitUI had to fall back to a narrower target than the full scope.
    pub fn request_force_kill(&mut self, window: &Window) {
        let Some(plan) = self.plan_force_kill(window) else {
            tracing::warn!("force-kill: cannot identify the client behind this window");
            return;
        };

        if self.config.window_controls.confirm_force_kill {
            self.open_force_kill_confirmation(window.clone(), plan);
        } else {
            self.force_kill_window(window);
        }
    }

    /// RED. Terminate the application's process scope.
    ///
    /// Resolves the target now and carries it out. Use
    /// [`Self::request_force_kill`] for the path the window control takes,
    /// which confirms first.
    pub fn force_kill_window(&mut self, window: &Window) -> Option<KillPlan> {
        let plan = self.plan_force_kill(window)?;
        self.execute_force_kill(window, plan.clone());
        Some(plan)
    }

    /// Carry out a force-kill against a plan that was resolved earlier.
    ///
    /// The plan is passed in rather than recomputed because the confirmation
    /// dialog described *this* plan to the user, and what they agreed to must
    /// be what happens.
    ///
    /// Sends SIGTERM now and schedules SIGKILL for whatever survives the
    /// grace period.
    pub fn execute_force_kill(&mut self, window: &Window, plan: KillPlan) {
        if let Some(caveat) = plan.caveat {
            tracing::warn!(
                pid = plan.pid,
                target = ?plan.target,
                "force-kill is using a narrower target than the application's \
                 full scope: {caveat}. Background helper processes may survive."
            );
        }

        let signalled = process::signal_target(&plan.target, Signal::Term);
        tracing::info!(
            pid = plan.pid,
            target = ?plan.target,
            signalled,
            "force-kill: sent SIGTERM to {}",
            plan.description
        );

        // The window is the user's only handle on the application, and after a
        // force-kill it is going away. Close it too, so a client that ignores
        // SIGTERM does not leave a window that answers to nothing until the
        // SIGKILL lands.
        self.close_window(window);

        // Give it a chance to exit cleanly, then kill what is left.
        let grace = Duration::from_millis(self.config.window_controls.force_kill_grace_ms);
        let target = plan.target.clone();
        let pid = plan.pid;
        if let Err(err) = self
            .loop_handle
            .insert_source(Timer::from_duration(grace), move |_, _, _state| {
                if process::target_is_alive(&target) {
                    let killed = process::signal_target(&target, Signal::Kill);
                    tracing::info!(
                        pid,
                        killed,
                        "force-kill: grace period expired, sent SIGKILL"
                    );
                } else {
                    tracing::debug!(pid, "force-kill: exited cleanly on SIGTERM");
                }
                TimeoutAction::Drop
            })
        {
            // If the timer cannot be scheduled we must not silently leave the
            // application half-killed: kill it now rather than never.
            tracing::error!("cannot schedule the force-kill grace timer: {err}");
            process::signal_target(&plan.target, Signal::Kill);
        }
    }
}
