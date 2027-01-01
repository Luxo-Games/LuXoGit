"""Time selected parts of existing Rust tests, including their UI waits.

Only instrument disposable copies. A step is identified by its full test
name, the first and last lines of a span and its line count.
A changed or ambiguous span must be reviewed before it can be timed.
"""
from pathlib import Path
from typing import NamedTuple


class Step(NamedTuple):
    metric: str
    case: str
    file: str
    count: int
    first: str
    last: str
    description: str
    when: str | None = None

    def insert(self, text):
        lines = text.splitlines(keepends=True)
        name = self.case.rsplit("/", 1)[-1].split("::")[-1]
        headers = [i for i, line in enumerate(lines) if line.lstrip().startswith(f"fn {name}() {{")]
        if len(headers) != 1:
            raise RuntimeError(f"Review the test declaration for {self.case} in {self.file}")
        header = headers[0]
        indent = " " * (len(lines[header]) - len(lines[header].lstrip()))
        end = next((i for i in range(header + 1, len(lines)) if lines[i].rstrip() == indent + "}"), None)
        if end is None or self.count < 1:
            raise RuntimeError(f"Review the test body for {self.case}")
        inner = indent + "    "
        spans = [i for i in range(header + 1, end - self.count + 1)
                 if lines[i].rstrip() == inner + self.first
                 and lines[i + self.count - 1].rstrip() == inner + self.last]
        if len(spans) != 1:
            raise RuntimeError(f"Review the action boundaries for {self.metric} in {self.file}")
        start = spans[0]
        report = f'println!("METRIC {self.metric} {{:.6}}", __bench_start.elapsed().as_secs_f64() * 1000.0);'
        if self.when:
            # Run every fixture assertion, but emit one measurement for the selected example.
            report = f"if {self.when} {{ {report} }}"
        lines.insert(start + self.count, inner + report + "\n")
        lines.insert(start, inner + "let __bench_start = std::time::Instant::now();\n")
        return "".join(lines), start + 1


# Only the action inside these boundaries is timed. The original test must
# complete successfully, including its checks outside the timed interval.
STEPS = [
    Step('updates_notice_ms',
         'luxogit/tests::updates::updates_open_from_both_views_and_download_only_on_request',
         'desktop/src/tests/updates.rs', 2,
         '    press(&mut ui, "Update available");',
         '    ui.wait("Restore the active worktree.");',
         'Open the Windows update notice and wait for its details',
         when='suffix == "win64.zip"'),
    Step('restart_changed_files_ms',
         'luxogit/tests::updates::updates_keep_accounts_tabs_and_git_changes_when_staged_files_disappear',
         'desktop/src/tests/updates.rs', 2,
         'press(&mut ui, "Install and restart");',
         'ui.wait("Couldn’t restart. Staged files changed. Download again.");',
         'Request restart and display the refusal after staged update files changed'),
    Step('terminal_history_five_ms',
         'luxogit/tests::repository_tools::terminal_inline_prompt_keeps_focus_and_recalls_edits_by_session',
         'desktop/src/tests/repository_tools.rs', 10,
         'for (key, line) in [',
         '}',
         'Five Up and Down keys with the recalled prompt verified after each'),
    Step('recover_commit_message_ms',
         'luxogit/tests::restart::crash_recovery_reviews_original_branch_before_replacing_new_text',
         'desktop/src/tests/restart.rs', 2,
         'restart(&mut ui, &file, None);',
         'ui.wait("Review saved draft");',
         'Restart the test session after a branch change and show the draft review offer'),
    Step('pull_preference_ms',
         'luxogit/tests::pull::repository_preferences_restore_and_switch_only_the_open_review',
         'desktop/src/tests/pull.rs', 3,
         'set_preference(&mut rebase, "Rebase");',
         'let saved = Profile::load(&profile).unwrap();',
         'Choose Rebase and persist and reload the repository preferences'),
    Step('interrupt_and_status_ms',
         'luxogit/tools::terminal::tests::interrupt_keeps_shell_state_and_leaves_other_tab_running',
         'desktop/src/tools/terminal.rs', 11,
         'interrupt(&a);',
         'let output = wait_for(&a, "retained");',
         'Interrupt a command and wait for Git status and a shell variable in the same terminal'),
    Step('open_changes_diff_ms',
         'luxogit/tests::viewer::changes_viewer_keeps_the_staged_snapshot_and_commit_message',
         'desktop/src/tests/viewer.rs', 4,
         'row(&mut ui, 0);',
         'ui.wait("Show staged");',
         'Open a changed file and show the unstaged patch and staged toggle'),
    Step('resume_comparison_ms',
         'luxogit/tests::restart::comparison_progress_resumes_exact_patches_per_worktree',
         'desktop/src/tests/restart.rs', 2,
         'reopen(&mut ui, &root);',
         'ui.wait("2 of 5 reviewed");',
         'Reopen the original checkout and display two of five files reviewed'),
    Step('post_push_lookup_ms',
         'luxogit/tests::repository_tools::published_request_follows_push_destination_and_requires_confirmation',
         'desktop/src/tests/repository_tools.rs', 3,
         'press(&mut ui, "Create or view request…");',
         'ui.wait(matching);',
         'Show the simulated matching request from a successful push receipt'),
    Step('create_graph_worktree_ms',
         'luxogit/tests::worktrees::graph_worktree_opens_the_older_commit_and_leaves_the_original_draft_and_edits',
         'desktop/src/tests/worktrees.rs', 3,
         'ui.click("Create worktree");',
         'ui.wait_for_branch("hotfix/older");',
         'Confirm a new worktree at an older commit and activate the linked branch'),
    Step('hidden_staged_warning_ms',
         'luxogit/tests::staging_keys::filtering_never_limits_commit_scope_or_drops_the_draft',
         'desktop/src/tests/staging_keys.rs', 5,
         'ui.click("item2");',
         'ui.wait("Commit includes 2 staged · 1 hidden");',
         'Replace a filter and show that one staged path is hidden'),
    Step('refresh_switched_draft_ms',
         'luxogit/tests::restart::live_branch_switch_sets_aside_both_messages_and_never_submits_on_review',
         'desktop/src/tests/restart.rs', 2,
         'ui.key(Key::F5, Modifiers::NONE);',
         'ui.wait("Review draft");',
         'Refresh after an external branch switch and show the draft review warning'),
    Step('return_to_terminal_ms',
         'luxogit/tests::exit::terminal_tab_close_protects_hidden_input_directory_and_history',
         'desktop/src/tests/exit.rs', 3,
         'ui.key(Key::Delete, Modifiers::NONE);',
         'ui.wait("unfinished");',
         'Request a tab close and return to the hidden terminal with its input intact'),
    Step('classify_dependency_errors_ms',
         'luxogit_core/dependency::tests::setup_shortcut_requires_a_specific_dependency_diagnostic',
         'core/src/dependency.rs', 20,
         'for kind in [ErrorKind::NotFound, ErrorKind::PermissionDenied] {',
         '}',
         'Classify launch errors and diagnostic examples including negative checks'),
    Step('parse_setup_reports_ms',
         'luxogit/setup::system::tests::distinguish_required_installs_from_optional_and_manual_fixes',
         'desktop/src/setup/system.rs', 27,
         'let missing = Report::from_check(false, false,',
         'assert!(ready.accounts && ready.details.is_empty() && ready.proposal.is_none());',
         'Parse and verify four prepared dependency reports including missing Difftastic'),
    Step('compact_previews_ms',
         'luxogit/tests::accessibility::compact_comparison_keeps_both_keyboard_previews_and_exact_tips',
         'desktop/src/tests/accessibility.rs', 3,
         'ui.key(Key::F2, Modifiers::NONE);',
         'ui.wait("Rebase feature/share onto main");',
         'Open both comparison preview choices with F2 in a compact window'),
    Step('focus_three_draft_tabs_ms',
         'luxogit/tests::exit::keyboard_tab_labels_distinguish_message_file_edits_and_disk_changes',
         'desktop/src/tests/exit.rs', 40,
         'for (index, state) in [',
         '}',
         'Focus three tabs and check accessibility labels for drafts and disk edits'),
    Step('restore_three_views_ms',
         'luxogit/tests::restart::restores_order_active_worktree_and_views_without_replaying_checkout',
         'desktop/src/tests/restart.rs', 6,
         'restart(&mut ui, &file, None);',
         'wait_for_page(tab, &ui.ctx);',
         'Restore three checkouts and wait for the active history page'),
    Step('change_provider_ms',
         'luxogit/tests::account_forms::hosted_sign_in_uses_the_selected_provider_and_keeps_the_username',
         'desktop/src/accounts/tests.rs', 4,
         'press(&mut ui, "GitLab.com");',
         'ui.wait("Sign in…");',
         'Switch the sign-in form to GitLab and wait for the retained username'),
    Step('clone_add_account_ms',
         'luxogit/tests::account_forms::switching_hosts_and_adding_accounts_resumes_the_clone_on_the_right_login',
         'desktop/src/accounts/tests.rs', 2,
         'press(&mut ui, "Add account");',
         'ui.wait("@jack");',
         'Add a simulated account and show the new clone identity'),
    Step('checkout_tracking_branch_ms',
         'tracking/explicit_tracking_can_switch_and_never_uses_an_unreviewed_remote_tip',
         'core/tests/tracking.rs', 1,
         'repo.checkout(&create()).unwrap();',
         'repo.checkout(&create()).unwrap();',
         'Check out the reviewed remote tip as a local tracking branch'),
    Step('columns_apply_cancel_ms',
         'luxogit/settings::tests::applied_pattern_is_still_a_draft_until_columns_are_applied',
         'desktop/src/settings.rs', 29,
         'for action in [Action::Cancel, Action::Apply] {',
         '}',
         'Preview a date format and reorder columns with both Cancel and Apply'),
    Step('lane_shape_checks_ms',
         'luxogit/lanes::tests::both_styles_connect_the_same_centers_at_every_spacing',
         'desktop/src/lanes.rs', 27,
         'for height in [20.0, 24.0, 56.0] {',
         '}',
         'Build and check three edge shapes at nine spacing and height combinations'),
    Step('cancel_and_wait_for_page_ms',
         'luxogit/tests::cancel_distant_jump_keeps_selection_and_the_loaded_page',
         'desktop/src/tests.rs', 2,
         'tab.cancel_jump();',
         'wait_for_page(&mut tab, &ctx);',
         'Cancel a distant jump and wait for the page to finish loading'),
    Step('reorder_tabs_ms',
         'luxogit/tests::account_forms::dragging_reorders_tabs_and_overflow_keeps_the_add_menu_visible',
         'desktop/src/accounts/tests.rs', 5,
         'ui.pointer(start, true);',
         'ui.pointer(end, false);',
         'Drag the first of three tabs onto the third'),
    Step('compact_settings_ms',
         'luxogit/tests::account_forms::compact_settings_keep_navigation_and_actions_visible',
         'desktop/src/accounts/tests.rs', 2,
         'press(&mut ui, "Cloning");',
         'ui.wait("Default parent folder");',
         'Navigate to Cloning in the compact settings window'),
    Step('contrast_and_zoom_ms',
         'luxogit/tests::accessibility::compact_accessibility_dialog_previews_cancels_and_applies',
         'desktop/src/tests/accessibility.rs', 3,
         'ui.click("High contrast");',
         'ui.wait("Using 100% to fit this window. Enlarge it to use 150%.");',
         'Preview high contrast and 150% zoom including the compact size warning'),
    Step('open_history_diff_ms',
         'luxogit/tests::viewer::history_full_view_switches_files_and_shows_the_selected_commit_diff',
         'desktop/src/tests/viewer.rs', 4,
         'ui.click_at(pos);',
         'ui.wait("+Notes");',
         'Double-click a historical file and display its patch'),
    Step('save_file_draft_ms',
         'luxogit/viewer::tests::dirty_draft_survives_escape_and_keyboard_save_only_updates_disk',
         'desktop/src/viewer.rs', 6,
         'frame(',
         'wait(&ctx, &mut tab);',
         'Save an edited file with Command+S and wait for completion'),
    Step('push_bound_commit_ms',
         'sync/commit_and_push_binds_both_the_parent_and_result',
         'core/tests/sync.rs', 1,
         'dest.push_commit(&fresh, &tip).unwrap();',
         'dest.push_commit(&fresh, &tip).unwrap();',
         'Push an already created and reviewed commit to a local peer'),
    Step('reject_pre_push_ms',
         'sync/hook_push_receives_stdin_and_can_reject_publication',
         'core/tests/sync.rs', 7,
         'let (outcome, _) = luxogit_core::with_hook_permissions(',
         ');',
         'Run a local pre-push hook through the refusal'),
    Step('timeline_stash_working_ms',
         'luxogit/tests::timeline::working_row_above_newer_tip_and_stashes_opens_and_returns_to_the_top',
         'desktop/src/tests/timeline.rs', 5,
         'ui.app.tabs[0] = Session::open(dir.to_owned()).unwrap();',
         'let head = ui.wait("Start");',
         'Open a detached session with a stash and show working changes and both commits'),
    Step('open_structural_diff_ms',
         'luxogit/tests::structural_review_follows_merge_base_and_swap_sides',
         'desktop/src/tests.rs', 4,
         'ui.click("Structural");',
         'ui.wait("item = \\"Share\\"");',
         'Request a structural incoming TOML diff and show both values'),
    Step('first_setup_display_ms',
         'luxogit/tests::setup::first_launch_checks_once_and_continues_without_installing_or_registering',
         'desktop/src/tests/setup.rs', 4,
         'ui.app.setup = crate::setup::Setup::new(Some(marker.clone()));',
         'ui.wait("Difftastic (optional)");',
         'Start the simulated setup check and show required and optional tools'),
    Step('dock_inspector_five_ms',
         'luxogit/inspector::tests::docking_keeps_comparison_filter_focus_and_first_rendered_line',
         'desktop/src/inspector/tests.rs', 32,
         'for (dock, tree, view) in [',
         '}',
         'Check five docking and layout changes while preserving the visible patch line and focus'),
    Step('checkout_detached_ms',
         'luxogit/tests::commit_menu_keeps_selection_until_confirm_and_can_rescue_detached_head',
         'desktop/src/tests.rs', 2,
         'ui.click("Checkout commit");',
         'ui.wait_for_operation("Checkout commit");',
         'Confirm a detached checkout and wait for the operation'),
    Step('pull_merge_commit_ms',
         'luxogit/tests::pull::diverged_pull_explicit_clean_merge_records_both_parents',
         'desktop/src/tests/pull.rs', 2,
         'ui.click("Merge");',
         'ui.wait_for_operation("Merge");',
         'Confirm a clean merge after a diverged local pull'),
    Step('merge_two_parents_ms',
         'resolve/guarded_clean_merge_is_final_and_keeps_source',
         'core/tests/resolve.rs', 1,
         'repo.merge_step(&source, &target, MergeStep::Merge).unwrap();',
         'repo.merge_step(&source, &target, MergeStep::Merge).unwrap();',
         'Apply a reviewed clean two-parent merge while keeping the source'),
    Step('pick_one_commit_ms',
         'transplant/cherry_pick_requires_separate_checkout_and_preserves_source',
         'core/tests/transplant.rs', 4,
         'Repository::open(p)',
         '    .unwrap();',
         'Reopen the target and apply a single cherry-pick after explicit checkout'),
    Step('squash_staged_result_ms',
         'transplant/squash_on_diverged_target_needs_a_separate_commit_and_aborts_cleanly',
         'core/tests/transplant.rs', 4,
         'repo.transplant(&a, &b, Squash, false).unwrap();',
         'assert_eq!(changes.transplant, Some(Squash));',
         'Apply a squash and check HEAD and the resulting working changes before commit'),
    Step('rebase_clean_two_ms',
         'replay/branch_switch_is_separate_and_clean_replay_changes_only_source',
         'core/tests/replay.rs', 1,
         'repo.start_rebase(&source, &target, Start).unwrap();',
         'repo.start_rebase(&source, &target, Start).unwrap();',
         'Apply a clean rebase of two commits after checkout'),
    Step('abort_paused_rebase_ms',
         'luxogit/tests::workflows::rebase_requires_separate_checkout_and_confirmed_abort',
         'desktop/src/tests/workflows.rs', 3,
         'ui.click("Restore original branch");',
         'ui.wait("Rebase aborted");',
         'Confirm abort of a paused rebase and wait for the restored branch'),
    Step('drag_stage_and_unstage_ms',
         'luxogit/tests::workflows::changes_lead_the_timeline_and_files_drag_in_both_directions',
         'desktop/src/tests/workflows.rs', 9,
         'for (action, status) in [("stage", "Staged   1"), ("unstage", "Unstaged   1")] {',
         '}',
         'Drag one file to stage and then unstage it with a status check after each drop'),
    Step('fast_forward_linked_ms',
         'luxogit/tests::worktrees::linked_merge_preview_moves_to_the_target_and_waits_for_confirmation',
         'desktop/src/tests/worktrees.rs', 2,
         'ui.click("Fast-forward main");',
         'ui.wait_for_operation("Fast-forward main");',
         'Confirm a fast-forward in a linked worktree while a draft remains in the source'),
    Step('confirm_account_unlink_ms',
         'luxogit/tests::account_forms::linked_accounts_fit_and_unlink_requires_confirmation',
         'desktop/src/accounts/tests.rs', 3,
         'press(&mut ui, "Unlink");',
         'press(&mut ui, "Unlink");',
         'Open the unlink warning again and confirm removing a simulated account'),
    Step('save_graph_preferences_ms',
         'luxogit/profile::tests::profile_round_trip_reset_and_invalid_values',
         'desktop/src/profile.rs', 3,
         'p.zoom = 125;',
         'assert_eq!(Profile::load(&file).unwrap(), p);',
         'Set zoom and save and reload customized graph preferences'),
    Step('revert_merge_mainline_ms',
         'transplant/revert_merge_requires_mainline_and_previews_the_inverse_patch',
         'core/tests/transplant.rs', 2,
         'repo.transplant(&merge, &dest, Revert(Some(1)), false)',
         '    .unwrap();',
         'Apply a merge revert using the reviewed first parent'),
    Step('commit_with_hooks_ms',
         'changes/hook_commit_preflight_veto_message_and_post_failure',
         'core/tests/changes.rs', 2,
         'let (result, warnings) = luxogit_core::with_hook_permissions(|_| Ok(()), apply);',
         'result.unwrap();',
         'Commit with a message hook and a post-commit warning on a local fixture'),
    Step('open_gitlab_guide_ms',
         'luxogit/tests::account_forms::gitlab_guide_preserves_account_fields_and_uses_the_selected_instance',
         'desktop/src/accounts/tests.rs', 2,
         'press(&mut ui, "Setup guide");',
         'ui.wait("Set up self-hosted GitLab");',
         'Open the setup guide from a simulated self-hosted GitLab sign-in form'),
    Step('pick_merge_mainline_ms',
         'transplant/merge_commit_pick_needs_a_valid_mainline_and_projects_one_parent',
         'core/tests/transplant.rs', 2,
         'repo.transplant(&pick, &dest, CherryPick(Some(1)), false)',
         '    .unwrap();',
         'Cherry-pick a merge using the reviewed first parent'),
]


def selected(filters):
    group = {s.case: s for s in STEPS if not filters or any(f in s.case for f in filters)}
    if not group or len({s.case for s in STEPS}) != len(STEPS) or len({s.metric for s in STEPS}) != len(STEPS):
        raise RuntimeError("Empty action selection or duplicate test or metric in steps.py")
    return group


def cargo_targets(group):
    """Compile the selected test binaries in the workspace, including core integration tests."""
    flags = []
    for name in sorted({step.case.split("/", 1)[0] for step in group.values()}):
        if name == "luxogit_core":
            flags.append("--lib")
        elif name == "luxogit":
            flags.extend(["--bin", name])
        else:
            flags.extend(["--test", name])
    return flags


def instrument(workspace: Path, group):
    # Work in descending line order so the manifest records the original source lines.
    files = {}
    ranges = {}
    for step in group.values():
        path = workspace / step.file
        if path not in files:
            files[path] = path.read_text(encoding="utf-8")
        _, first = step.insert(files[path])
        ranges[step.case] = dict(file=step.file, metric=step.metric, description=step.description,
                                 first=first, last=first + step.count - 1)
    for step in sorted(group.values(), key=lambda s: ranges[s.case]["first"], reverse=True):
        path = workspace / step.file
        files[path], _ = step.insert(files[path])
    for path, text in files.items():
        path.write_text(text, encoding="utf-8", newline="\n")
    return ranges
