//! Use the same verified login and isolated HTTPS transport as project discovery.
use super::*;
use serde_json::json;

#[derive(Debug, PartialEq, Eq)]
pub struct OpenRequest {
    pub number: u64,
    pub title: String,
    pub author: String,
    pub source: String,
    pub target: String,
}

pub const REQUESTS_PER_PAGE: usize = 20;

#[derive(Debug)]
pub struct PublishedRequests {
    pub default_branch: Option<String>,
    pub requests: Vec<OpenRequest>,
}

pub(crate) struct Project {
    access: Credential,
    endpoint: String,
    github: bool,
}

fn encode(value: &str) -> String {
    let mut result = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            result.push(byte as char);
        } else {
            result.push_str(&format!("%{byte:02X}"));
        }
    }
    result
}

impl Project {
    pub fn new(account: &Connection, endpoint: &str, user: Option<&str>) -> Result<Self> {
        let path = account.path(endpoint)?;
        let github = account.host == GITHUB;
        let endpoint_url = if github {
            format!("repos/{path}")
        } else {
            format!("projects/{}", encode(path))
        };
        Ok(Self {
            access: account.authorize(endpoint, user)?,
            endpoint: account.api(&endpoint_url),
            github,
        })
    }

    fn call(&self, path: &str, method: &str, body: Option<Value>) -> Result<Value> {
        let header = format!("Authorization: Bearer {}\n", self.access.password);
        let url = format!("{}{path}", self.endpoint);
        let bytes = api_request(&url, header.as_bytes(), method, body.as_ref()).map_err(|error| {
            if crate::dependency::diagnosed(&error.to_string()) {
                return error;
            }
            Error::other(
                "Provider request failed or was not confirmed. Check the project, permissions and current server state.",
            )
        })?;
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&bytes).map_err(|_| failed())
    }

    fn requests(&self) -> &'static str {
        if self.github {
            "/pulls"
        } else {
            "/merge_requests"
        }
    }

    pub fn open_requests(&self, page: u32) -> Result<Vec<OpenRequest>> {
        if page == 0 {
            return Err(Error::other("Request pages start at 1."));
        }
        let filter = if self.github {
            "state=open"
        } else {
            "state=opened&scope=all"
        };
        self.page(filter, page, None).map(|(_, rows)| rows)
    }

    /// Ask about the branch actually published, including requests to targets
    /// other than the default. Branch names alone cannot identify forks.
    pub fn published_requests(&self, source: &str) -> Result<PublishedRequests> {
        let project = self.call("", "GET", None)?;
        let id = project["id"]
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or_else(failed)?;
        let default_branch = project["default_branch"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let filter = if self.github {
            let owner = project["owner"]["login"].as_str().ok_or_else(failed)?;
            format!("state=open&head={}%3A{}", encode(owner), encode(source))
        } else {
            format!("state=opened&scope=all&source_branch={}", encode(source))
        };
        let mut requests = Vec::new();
        for page in 1..=30 {
            let (count, rows) = self.page(&filter, page, Some(id))?;
            requests.extend(rows.into_iter().filter(|r| r.source == source));
            if count < REQUESTS_PER_PAGE {
                return Ok(PublishedRequests {
                    default_branch,
                    requests,
                });
            }
        }
        Err(Error::other(
            "Too many results to verify all matches. Check open requests on the host.",
        ))
    }

    fn page(
        &self,
        filter: &str,
        page: u32,
        project: Option<u64>,
    ) -> Result<(usize, Vec<OpenRequest>)> {
        let path = format!(
            "{}?{filter}&per_page={REQUESTS_PER_PAGE}&page={page}",
            self.requests()
        );
        let response = self.call(&path, "GET", None)?;
        let malformed = || Error::other("The host returned an invalid list of requests.");
        let text = |value: &Value| value.as_str().map(str::to_owned).ok_or_else(malformed);
        let items = response.as_array().ok_or_else(malformed)?;
        let mut rows = Vec::new();
        for item in items {
            if let Some(project) = project {
                let (from, to) = if self.github {
                    (&item["head"]["repo"]["id"], &item["base"]["repo"]["id"])
                } else {
                    (&item["source_project_id"], &item["target_project_id"])
                };
                if from.as_u64().ok_or_else(malformed)? != project
                    || to.as_u64().ok_or_else(malformed)? != project
                {
                    continue;
                }
            }
            let (id, author, source, target) = if self.github {
                (
                    &item["number"],
                    &item["user"]["login"],
                    &item["head"]["ref"],
                    &item["base"]["ref"],
                )
            } else {
                (
                    &item["iid"],
                    &item["author"]["username"],
                    &item["source_branch"],
                    &item["target_branch"],
                )
            };
            rows.push(OpenRequest {
                number: id.as_u64().filter(|n| *n > 0).ok_or_else(malformed)?,
                title: text(&item["title"])?,
                author: author.as_str().unwrap_or("Unknown author").to_owned(),
                source: text(source)?,
                target: text(target)?,
            });
        }
        Ok((items.len(), rows))
    }

    pub fn create(&self, source: &str, target: &str, title: &str) -> Result<String> {
        let body = if self.github {
            json!({"head":source,"base":target,"title":title})
        } else {
            json!({"source_branch":source,"target_branch":target,"title":title})
        };
        let result = self.call(self.requests(), "POST", Some(body))?;
        let (id, url) = if self.github {
            ("number", "html_url")
        } else {
            ("iid", "web_url")
        };
        Ok(format!(
            "Created #{}   {}",
            result[id],
            result[url].as_str().unwrap_or_default()
        ))
    }

    fn item(&self, id: u64) -> String {
        format!("{}/{id}", self.requests())
    }

    pub fn inspect(&self, id: u64) -> Result<(String, String)> {
        let path = self.item(id);
        let item = self.call(&path, "GET", None)?;
        let (source, target, sha, files) = if self.github {
            (
                &item["head"]["ref"],
                &item["base"]["ref"],
                &item["head"]["sha"],
                "files",
            )
        } else {
            (
                &item["source_branch"],
                &item["target_branch"],
                &item["sha"],
                "diffs",
            )
        };
        let tip = sha.as_str().ok_or_else(failed)?;
        let mut summary = format!(
            "#{id}   {}\n{source} → {target}\n{tip}\n",
            item["title"].as_str().ok_or_else(failed)?
        );
        for page in 1..=30 {
            let response = self.call(
                &format!("{path}/{files}?per_page=100&page={page}"),
                "GET",
                None,
            )?;
            let list = response.as_array().ok_or_else(failed)?;
            for file in list {
                let (name, patch) = if self.github {
                    ("filename", "patch")
                } else {
                    ("new_path", "diff")
                };
                summary.push_str(&format!(
                    "\n{}\n{}\n",
                    file[name].as_str().unwrap_or_default(),
                    file[patch]
                        .as_str()
                        .unwrap_or("No text patch supplied by the host.")
                ));
                if summary.len() > LIMIT {
                    return Err(Error::other(
                        "Review exceeds 4 MiB. Open this change on the host.",
                    ));
                }
            }
            if list.len() < 100 {
                break;
            }
            if page == 30 {
                return Err(Error::other("Review exceeds the provider file limit."));
            }
        }
        Ok((summary, tip.into()))
    }

    pub fn comment(&self, id: u64, tip: &str, message: &str) -> Result<String> {
        let (route, body) = if self.github {
            (
                "reviews",
                json!({"body":message,"event":"COMMENT","commit_id":tip}),
            )
        } else {
            (
                "notes",
                json!({"body":format!("Review of {tip}\n\n{message}")}),
            )
        };
        self.call(&format!("{}/{route}", self.item(id)), "POST", Some(body))?;
        Ok(format!("Submitted review on #{id} at {tip}."))
    }

    fn protection(&self, branch: &str) -> String {
        let branch = encode(branch);
        if self.github {
            format!("/branches/{branch}/protection")
        } else {
            format!("/protected_branches/{branch}")
        }
    }

    pub fn rules(&self, branch: &str) -> Result<(String, bool)> {
        let project = self.call("", "GET", None)?;
        let rules = self.call(&self.protection(branch), "GET", None)?;
        let allowed = if self.github {
            project["permissions"]["admin"] == true
        } else {
            ["project_access", "group_access"].iter().any(|key| {
                project["permissions"][key]["access_level"]
                    .as_u64()
                    .unwrap_or(0)
                    >= 40
            })
        };
        let details = if self.github {
            format!(
                "Required approvals   {}\nRequired checks   {}\nRestricted push   {}\nAdmin enforcement   {}\nForce pushes allowed   {}",
                rules["required_pull_request_reviews"]["required_approving_review_count"],
                rules["required_status_checks"]["contexts"],
                !rules["restrictions"].is_null(),
                rules["enforce_admins"]["enabled"],
                rules["allow_force_pushes"]["enabled"]
            )
        } else {
            format!(
                "Push access   {}\nMerge access   {}\nForce pushes allowed   {}",
                rules["push_access_levels"],
                rules["merge_access_levels"],
                rules["allow_force_push"]
            )
        };
        let mut reasons = Vec::new();
        if self.github {
            if !rules["required_pull_request_reviews"].is_null() {
                reasons.push("Changes must go through a pull request with the required reviews.");
            }
            if !rules["required_status_checks"].is_null() {
                reasons.push("Required checks must pass before updating this branch.");
            }
            if !rules["restrictions"].is_null() {
                reasons.push("Only listed users, teams or apps can push directly.");
            }
            if rules["required_signatures"]["enabled"] == true {
                reasons.push("Commits must have verified signatures.");
            }
            if rules["allow_force_pushes"]["enabled"] == false {
                reasons.push("The branch rule blocks force pushes, including pushes with a lease.");
            }
        } else {
            if rules["push_access_levels"].is_array() {
                reasons.push("Direct pushes require an allowed role or an explicit push grant.");
            }
            if rules["allow_force_push"] == false {
                reasons.push("The branch rule blocks force pushes, including pushes with a lease.");
            }
        }
        if !allowed {
            reasons.push("The connected account has read-only controls for these rules.");
        }
        Ok((
            format!(
                "Protected branch   {branch}\n{details}\n\n{}\n\n{}",
                reasons.join("\n"),
                serde_json::to_string_pretty(&rules)?
            ),
            allowed,
        ))
    }

    pub fn change_label(&self, enable: bool) -> &'static str {
        match (self.github, enable) {
            (true, true) => "Enforce branch rules for administrators",
            (true, false) => "Allow administrators to bypass these rules",
            (false, true) => "Block force pushes",
            (false, false) => "Allow force pushes for users with push access",
        }
    }

    pub fn protect(&self, branch: &str, enable: bool) -> Result<String> {
        let path = self.protection(branch);
        if self.github {
            self.call(
                &format!("{path}/enforce_admins"),
                if enable { "POST" } else { "DELETE" },
                None,
            )?;
        } else {
            self.call(&path, "PATCH", Some(json!({"allow_force_push":!enable})))?;
        }
        Ok(self.rules(branch)?.0)
    }
}
