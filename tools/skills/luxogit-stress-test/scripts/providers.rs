// Included only inside core::hosting's cfg(test) module. Every API call
// consumes a queued reply. No HTTP, real account, helper or keychain.
mod provider_benchmark {
    use super::*;
    use std::time::Instant;

    // The existing mock transport requires static strings. Each fixture is
    // created once for the life of this single-test child process.
    fn fixture(text: String) -> &'static str {
        text.leak()
    }

    fn sample<T>(label: &str, replies: &[Reply], read: impl Fn() -> T, check: impl Fn(T)) {
        let mut samples = Vec::new();
        for n in 0..34 {
            expect(replies);
            let start = Instant::now();
            let result = read();
            let ms = start.elapsed().as_secs_f64() * 1000.;
            expect(&[]);
            check(result);
            if n >= 3 {
                samples.push(ms);
            }
        }
        samples.sort_by(f64::total_cmp);
        println!("METRIC {label}_median_ms {:.6}", samples[15]);
        println!("METRIC {label}_p95_ms {:.6}", samples[29]);
    }

    fn project(github: bool) -> reviews::Project {
        let (host, url, user) = if github {
            (GITHUB, "https://github.com/studio/Folio.git", USER)
        } else {
            (
                "https://gitlab.com",
                "https://gitlab.com/group/studio/Folio",
                (
                    "https://gitlab.com/api/v4/user",
                    r#"{"username":"sam","id":9}200"#,
                ),
            )
        };
        let account = Connection::from_profile(host, "sam", 9).unwrap();
        expect(&[GET, user]);
        let result = reviews::Project::new(&account, url, Some("sam")).unwrap();
        expect(&[]);
        result
    }

    const GH: &str = "https://api.github.com/repos/studio/Folio";
    const GL: &str = "https://gitlab.com/api/v4/projects/group%2Fstudio%2FFolio";

    #[test]
    fn simulated_branch_protection() {
        let repo = project(true);
        for n in [1, 128, 512] {
            let contexts: Vec<_> = (1..=n).map(|i| format!("build-{i:04}")).collect();
            let rules = json!({"required_status_checks":{"contexts":contexts},
                "enforce_admins":{"enabled":true},"allow_force_pushes":{"enabled":false}});
            let replies = [
                (GH, r#"{"permissions":{"admin":true}}200"#),
                (
                    fixture(format!("{GH}/branches/feature%2Fshare/protection")),
                    fixture(format!("{rules}200")),
                ),
            ];
            sample(
                &format!("mock_github_rules_{n}"),
                &replies,
                || repo.rules("feature/share").unwrap(),
                |(summary, allowed)| {
                    assert!(allowed && summary.contains("blocks force pushes"));
                    assert!(summary.contains(&format!("build-{n:04}")));
                },
            );
        }
        let repo = project(false);
        for level in [30, 40] {
            let info = json!({"permissions":{"project_access":{"access_level":level}}});
            let replies = [
                (GL, fixture(format!("{info}200"))),
                (
                    fixture(format!("{GL}/protected_branches/main")),
                    r#"{"allow_force_push":false}200"#,
                ),
            ];
            sample(
                &format!("mock_gitlab_rules_role_{level}"),
                &replies,
                || repo.rules("main").unwrap(),
                |(summary, allowed)| {
                    assert_eq!(allowed, level == 40);
                    assert_eq!(summary.contains("read-only controls"), !allowed);
                    assert!(summary.contains("blocks force pushes"));
                },
            );
        }
    }

    #[test]
    fn simulated_review_pages() {
        for github in [true, false] {
            let repo = project(github);
            let (host, route, files, metadata) = if github {
                (
                    "github",
                    format!("{GH}/pulls/5"),
                    "files",
                    r#"{"head":{"ref":"share","sha":"abc"},"base":{"ref":"main"},"title":"Share"}200"#,
                )
            } else {
                (
                    "gitlab",
                    format!("{GL}/merge_requests/5"),
                    "diffs",
                    r#"{"source_branch":"share","target_branch":"main","sha":"abc","title":"Share"}200"#,
                )
            };
            for n in [1usize, 100, 1000, 2999, 3000] {
                let mut replies = vec![(fixture(route.clone()), metadata)];
                // Exactly full responses require a short or empty page to mark the end.
                for page in 1..=(n / 100 + 1).min(30) {
                    let start = (page - 1) * 100;
                    let entries: Vec<_> = (start..n.min(start + 100))
                        .map(|i| {
                            let path = format!("src/item-{i:04}.txt");
                            if github {
                                json!({"filename":path,"patch":"+sample"})
                            } else {
                                json!({"new_path":path,"diff":"+sample"})
                            }
                        })
                        .collect();
                    replies.push((
                        fixture(format!("{route}/{files}?per_page=100&page={page}")),
                        fixture(format!("{}200", json!(entries))),
                    ));
                }
                sample(
                    &format!("mock_{host}_review_{n}"),
                    &replies,
                    || repo.inspect(5),
                    |result| {
                        if n == 3000 {
                            assert!(result.unwrap_err().to_string().contains("file limit"));
                        } else {
                            let (summary, tip) = result.unwrap();
                            assert_eq!(tip, "abc");
                            assert_eq!(summary.matches("+sample").count(), n);
                            assert!(summary.contains(&format!("src/item-{:04}.txt", n - 1)));
                        }
                    },
                );
            }
        }
    }
}
