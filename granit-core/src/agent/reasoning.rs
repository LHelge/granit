//! The reasoning efforts a model takes: what the chat's picker offers, which
//! effort a stored setting comes to on the model, and what a request
//! carries for it.
//!
//! The facts come from rig's model catalog (`DynModel::spec`, its
//! `ReasoningSupport` and `ReasoningSupport::choices`). An Ollama model
//! whose controls the catalog does not list is asked about at the daemon
//! (`/api/show`, its `capabilities`), which says whether it thinks but not
//! at which levels: such a model is offered Auto, Off and On. Anything else
//! the catalog does not know is offered Auto only. Nothing a model would
//! refuse is ever sent, and the stored setting is never rewritten: a model
//! that does not take it is used at the nearest effort it does.

use granit_types::{ProviderConfig, ReasoningEffort};
use rig_core::catalog::ReasoningSupport;
use rig_core::completion::Reasoning;
use rig_core::operation::Completion;
use rig_core::DynModel;

/// What is known of a model's reasoning controls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelReasoning {
    /// rig's catalog facts.
    Catalog(ReasoningSupport),
    /// An Ollama model whose daemon reports the `thinking` capability, and
    /// whose levels nobody lists: thinking is on (`think: true`) or off.
    OllamaThinking,
    /// Nothing is known, or the model does not think: only Auto.
    Unknown,
}

/// One effort the picker offers: the stored value and what it is called
/// for this model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffortChoice {
    pub effort: ReasoningEffort,
    pub label: &'static str,
}

impl EffortChoice {
    fn of(effort: ReasoningEffort) -> Self {
        Self {
            effort,
            label: effort.label(),
        }
    }
}

/// What a request carries for the effort.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SentReasoning {
    /// rig's portable option; `None` for the provider's default.
    pub reasoning: Option<Reasoning>,
    /// Ollama's `think: true`, sent as a raw request field
    /// ([`ollama_think`]), for a model that takes no level.
    pub think: bool,
}

/// The raw request field that turns an Ollama model's thinking on.
pub(crate) fn ollama_think() -> serde_json::Value {
    serde_json::json!({ "think": true })
}

/// Granit's effort for a rig choice name: `default` is Auto; levels and
/// named budgets Granit has no word for (`minimal`, `xhigh`, `max`, …) are
/// not offered.
fn effort_named(name: &str) -> Option<ReasoningEffort> {
    Some(match name {
        "default" => ReasoningEffort::Auto,
        "off" => ReasoningEffort::Off,
        "low" => ReasoningEffort::Low,
        "medium" => ReasoningEffort::Medium,
        "high" => ReasoningEffort::High,
        _ => return None,
    })
}

impl ModelReasoning {
    /// The efforts the picker offers, Auto first: the catalog's choices
    /// that Granit has a word for, Auto, Off and On (shown for `Medium`)
    /// for an Ollama model that thinks, else Auto alone.
    pub fn choices(&self) -> Vec<EffortChoice> {
        match self {
            Self::Catalog(support) => {
                let mut choices = vec![EffortChoice::of(ReasoningEffort::Auto)];
                for choice in support.choices() {
                    if let Some(effort) = effort_named(choice.name) {
                        if !choices.iter().any(|known| known.effort == effort) {
                            choices.push(EffortChoice::of(effort));
                        }
                    }
                }
                choices
            }
            Self::OllamaThinking => vec![
                EffortChoice::of(ReasoningEffort::Auto),
                EffortChoice::of(ReasoningEffort::Off),
                EffortChoice {
                    effort: ReasoningEffort::Medium,
                    label: "On",
                },
            ],
            Self::Unknown => vec![EffortChoice::of(ReasoningEffort::Auto)],
        }
    }

    /// The effort the model is used at for the stored one: `stored` when
    /// offered; on an Ollama model that only turns thinking on, Low and
    /// High are On (`Medium`); else Medium when offered, else Auto.
    pub fn effective(&self, stored: ReasoningEffort) -> ReasoningEffort {
        let choices = self.choices();
        let offered = |effort| choices.iter().any(|choice| choice.effort == effort);
        if offered(stored) {
            stored
        } else if offered(ReasoningEffort::Medium) {
            ReasoningEffort::Medium
        } else {
            ReasoningEffort::Auto
        }
    }

    /// What a request carries for the stored effort, by [`Self::effective`].
    pub(crate) fn sent(&self, stored: ReasoningEffort) -> SentReasoning {
        let effort = self.effective(stored);
        let mut sent = SentReasoning {
            reasoning: None,
            think: false,
        };
        match self {
            Self::Catalog(support) => {
                sent.reasoning = support
                    .choices()
                    .into_iter()
                    .find(|choice| effort_named(choice.name) == Some(effort))
                    .and_then(|choice| choice.reasoning);
            }
            Self::OllamaThinking => match effort {
                ReasoningEffort::Off => sent.reasoning = Some(Reasoning::Off),
                ReasoningEffort::Medium => sent.think = true,
                _ => {}
            },
            Self::Unknown => {}
        }
        sent
    }

    /// The facts of the built `model` of `provider`: the catalog's, or for
    /// a model the Ollama daemon is asked about, `probed` (what it
    /// answered; `Unknown` until it has).
    pub(crate) fn of_model(
        provider: &ProviderConfig,
        model: &DynModel<Completion>,
        probed: Option<&ModelReasoning>,
    ) -> Self {
        let listed = model.spec().map(|spec| spec.reasoning.clone());
        if asks_daemon(provider, listed.as_ref()) {
            return probed.cloned().unwrap_or(Self::Unknown);
        }
        listed.map_or(Self::Unknown, Self::Catalog)
    }

    /// The facts of the model `name` of `provider`, from rig's catalog and
    /// what its Ollama daemon said (`probed`).
    pub fn of(provider: &ProviderConfig, name: &str, probed: Option<&ModelReasoning>) -> Self {
        Self::of_model(provider, &super::completion_model(provider, name), probed)
    }

    /// Ask the Ollama daemon of `provider` about the model `name`
    /// (`POST /api/show`): `OllamaThinking` when its capabilities include
    /// `thinking`, else `Unknown`. `None` when there is no answer (the
    /// daemon is not running, the request failed or timed out, an HTTP
    /// error such as 404 for a model not pulled yet, or not an Ollama
    /// provider): nothing is known, so the host asks again later instead of
    /// recording it. A network call: run it off the UI thread.
    pub async fn probe(provider: &ProviderConfig, name: &str) -> Option<Self> {
        let ProviderConfig::Ollama { base_url } = provider else {
            return None;
        };
        let url = format!("{}/api/show", ollama_base(base_url.as_deref()));
        let answer = async {
            reqwest::Client::new()
                .post(&url)
                .json(&serde_json::json!({ "model": name }))
                .timeout(std::time::Duration::from_secs(10))
                .send()
                .await?
                .error_for_status()?
                .json::<serde_json::Value>()
                .await
        };
        match answer.await {
            Ok(show) if thinks(&show) => Some(Self::OllamaThinking),
            Ok(_) => Some(Self::Unknown),
            Err(err) => {
                log::warn!("Could not ask Ollama about {name}: {err}");
                None
            }
        }
    }
}

/// Whether the facts of `model` of `provider` come from the Ollama daemon:
/// an Ollama model the catalog does not list, or lists as reasoning
/// without its controls.
fn asks_daemon(provider: &ProviderConfig, listed: Option<&ReasoningSupport>) -> bool {
    matches!(provider, ProviderConfig::Ollama { .. })
        && matches!(listed, None | Some(ReasoningSupport::Unknown { .. }))
}

/// Where the facts of a model the Ollama daemon is asked about are kept
/// (the daemon's address and the model), `None` for any other model.
pub fn probe_key(provider: &ProviderConfig, name: &str) -> Option<String> {
    let ProviderConfig::Ollama { base_url } = provider else {
        return None;
    };
    let listed = super::completion_model(provider, name)
        .spec()
        .map(|spec| spec.reasoning.clone());
    asks_daemon(provider, listed.as_ref())
        .then(|| format!("{}\n{name}", ollama_base(base_url.as_deref())))
}

fn ollama_base(base_url: Option<&str>) -> &str {
    base_url
        .unwrap_or(super::DEFAULT_OLLAMA_BASE_URL)
        .trim_end_matches('/')
}

/// Whether an `/api/show` answer lists the `thinking` capability.
fn thinks(show: &serde_json::Value) -> bool {
    show.get("capabilities")
        .and_then(|capabilities| capabilities.as_array())
        .is_some_and(|capabilities| {
            capabilities
                .iter()
                .any(|capability| capability.as_str() == Some("thinking"))
        })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use rig_core::completion::Effort;

    fn efforts(facts: &ModelReasoning) -> Vec<(ReasoningEffort, &'static str)> {
        facts
            .choices()
            .into_iter()
            .map(|choice| (choice.effort, choice.label))
            .collect()
    }

    fn anthropic() -> ProviderConfig {
        ProviderConfig::Anthropic {
            api_key: "k".to_string().into(),
        }
    }

    fn ollama() -> ProviderConfig {
        ProviderConfig::Ollama {
            base_url: Some("http://127.0.0.1:9".into()),
        }
    }

    #[test]
    fn a_listed_model_offers_the_catalogs_choices() {
        use ReasoningEffort::*;
        let offered = |provider: &ProviderConfig, name: &str| {
            ModelReasoning::of(provider, name, None)
                .choices()
                .into_iter()
                .map(|choice| choice.effort)
                .collect::<Vec<_>>()
        };
        // Every listed model starts with Auto, the provider's default.
        for (provider, name) in [
            (anthropic(), "claude-sonnet-4-6"),
            (
                ProviderConfig::OpenAi {
                    api_key: "k".to_string().into(),
                },
                "gpt-5.5",
            ),
            (
                ProviderConfig::Gemini {
                    api_key: "k".to_string().into(),
                },
                "gemini-2.5-pro",
            ),
        ] {
            let choices = offered(&provider, name);
            assert_eq!(choices.first(), Some(&Auto), "{name}: {choices:?}");
        }
        // A model rig lists as not reasoning offers Auto alone, as does
        // gpt-4o.
        assert_eq!(
            offered(
                &ProviderConfig::OpenAi {
                    api_key: "k".to_string().into()
                },
                "gpt-4o"
            ),
            vec![Auto]
        );
        assert_eq!(offered(&ollama(), "llama3.2"), vec![Auto]);
        // gpt-oss takes its three levels, and cannot stop thinking.
        assert_eq!(
            offered(&ollama(), "gpt-oss:20b"),
            vec![Auto, Low, Medium, High]
        );
    }

    #[test]
    fn real_models_offer_what_rigs_catalog_lists() {
        use ReasoningEffort::*;
        let k = || granit_types::Secret::from("k".to_string());
        let offered = |provider: ProviderConfig, name: &str| {
            ModelReasoning::of(&provider, name, None)
                .choices()
                .into_iter()
                .map(|choice| choice.effort)
                .collect::<Vec<_>>()
        };
        let all = vec![Auto, Off, Low, Medium, High];
        // Levels (and `max`, which Granit leaves out); thinking can be off.
        assert_eq!(
            offered(
                ProviderConfig::Anthropic { api_key: k() },
                "claude-sonnet-4-6"
            ),
            all
        );
        // Budgets only: named budgets.
        assert_eq!(
            offered(
                ProviderConfig::Anthropic { api_key: k() },
                "claude-haiku-4-5"
            ),
            all
        );
        // Always reasons.
        assert_eq!(
            offered(ProviderConfig::OpenAi { api_key: k() }, "o3"),
            vec![Auto, Low, Medium, High]
        );
        assert_eq!(
            offered(ProviderConfig::Gemini { api_key: k() }, "gemini-2.5-pro"),
            vec![Auto, Low, Medium, High]
        );
        assert_eq!(
            offered(ProviderConfig::Gemini { api_key: k() }, "gemini-2.5-flash"),
            all
        );
        // One level: a stored Medium is used at Auto.
        let mistral = ModelReasoning::of(
            &ProviderConfig::Mistral { api_key: k() },
            "mistral-small-latest",
            None,
        );
        assert_eq!(
            efforts(&mistral),
            vec![(Auto, "Auto"), (Off, "Off"), (High, "High")]
        );
        assert_eq!(mistral.effective(Medium), Auto);
    }

    #[test]
    fn listed_facts_map_to_granits_efforts() {
        use ReasoningEffort::*;
        let levels = ModelReasoning::Catalog(ReasoningSupport::Listed {
            levels: vec![Effort::Minimal, Effort::Low, Effort::High, Effort::Max],
            budget: None,
            can_disable: true,
            default: None,
        });
        assert_eq!(
            efforts(&levels),
            vec![(Auto, "Auto"), (Off, "Off"), (Low, "Low"), (High, "High")]
        );
        // Medium is not offered: the stored Medium is used at Auto, a
        // stored High as is, and nothing for Medium is sent.
        assert_eq!(levels.effective(Medium), Auto);
        assert_eq!(levels.effective(High), High);
        assert_eq!(levels.sent(Medium).reasoning, None);
        assert_eq!(
            levels.sent(High).reasoning,
            Some(Reasoning::Effort(Effort::High))
        );

        // A budget-only model's named budgets are Low, Medium and High.
        let budget = ModelReasoning::Catalog(ReasoningSupport::Listed {
            levels: Vec::new(),
            budget: Some(1024..=32_000),
            can_disable: false,
            default: None,
        });
        assert_eq!(
            efforts(&budget),
            vec![
                (Auto, "Auto"),
                (Low, "Low"),
                (Medium, "Medium"),
                (High, "High")
            ]
        );
        assert_eq!(budget.effective(Off), Medium, "the nearest it takes");
        assert_eq!(
            budget.sent(Medium).reasoning,
            Some(Reasoning::Budget { tokens: 8192 })
        );
        // A model that does not reason is sent nothing.
        let none = ModelReasoning::Catalog(ReasoningSupport::None);
        assert_eq!(efforts(&none), vec![(Auto, "Auto")]);
        assert_eq!(none.effective(High), Auto);
        assert_eq!(
            none.sent(High),
            SentReasoning {
                reasoning: None,
                think: false
            }
        );
    }

    #[test]
    fn an_unknown_model_offers_auto_alone() {
        let compatible = ProviderConfig::OpenAiCompatible {
            api_key: "k".to_string().into(),
            base_url: "http://127.0.0.1:9/v1".into(),
        };
        let facts = ModelReasoning::of(&compatible, "my-model", None);
        assert_eq!(facts, ModelReasoning::Unknown);
        assert_eq!(efforts(&facts), vec![(ReasoningEffort::Auto, "Auto")]);
        assert_eq!(facts.sent(ReasoningEffort::High).reasoning, None);
        assert_eq!(probe_key(&compatible, "my-model"), None);
        // An unlisted Ollama model is unknown until its daemon answers.
        assert_eq!(
            ModelReasoning::of(&ollama(), "my-model:7b", None),
            ModelReasoning::Unknown
        );
        assert_eq!(
            ModelReasoning::of(
                &ollama(),
                "my-model:7b",
                Some(&ModelReasoning::OllamaThinking)
            ),
            ModelReasoning::OllamaThinking
        );
        assert_eq!(
            probe_key(&ollama(), "my-model:7b").as_deref(),
            Some("http://127.0.0.1:9\nmy-model:7b")
        );
        // A listed one with its controls is never asked about.
        assert_eq!(probe_key(&ollama(), "gpt-oss:20b"), None);
        assert_eq!(probe_key(&ollama(), "llama3.2"), None);
    }

    #[test]
    fn an_ollama_model_that_thinks_is_on_or_off() {
        use ReasoningEffort::*;
        let facts = ModelReasoning::OllamaThinking;
        assert_eq!(
            efforts(&facts),
            vec![(Auto, "Auto"), (Off, "Off"), (Medium, "On")]
        );
        for stored in [Low, Medium, High] {
            assert_eq!(facts.effective(stored), Medium, "{stored:?} is On");
            assert_eq!(
                facts.sent(stored),
                SentReasoning {
                    reasoning: None,
                    think: true
                }
            );
        }
        assert_eq!(facts.sent(Off).reasoning, Some(Reasoning::Off));
        assert_eq!(
            facts.sent(Auto),
            SentReasoning {
                reasoning: None,
                think: false
            }
        );
    }

    #[test]
    fn the_capabilities_say_whether_a_model_thinks() {
        let show = |json| thinks(&serde_json::from_str::<serde_json::Value>(json).unwrap());
        assert!(show(
            r#"{"capabilities":["completion","tools","thinking"]}"#
        ));
        assert!(!show(r#"{"capabilities":["completion","tools"]}"#));
        assert!(!show(r#"{"modelfile":"FROM x"}"#));
        assert!(!show(r#"{"capabilities":"thinking"}"#));
    }

    /// Answer one HTTP request on a loopback port with `body`, returning
    /// the base URL and the request as received.
    fn serve_once(body: &'static str) -> (String, std::thread::JoinHandle<String>) {
        serve_status_once("200 OK", body)
    }

    /// [`serve_once`] with the response's `status`.
    pub(crate) fn serve_status_once(
        status: &'static str,
        body: &'static str,
    ) -> (String, std::thread::JoinHandle<String>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut received = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = socket.read(&mut buf).unwrap();
                received.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&received);
                if let Some(at) = text.find("\r\n\r\n") {
                    let length: usize = text[..at]
                        .lines()
                        .find_map(|line| {
                            line.to_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().to_string())
                        })
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0);
                    if received.len() >= at + 4 + length {
                        break;
                    }
                }
                if n == 0 {
                    break;
                }
            }
            let reply = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(reply.as_bytes()).unwrap();
            String::from_utf8_lossy(&received).into_owned()
        });
        (base, server)
    }

    #[tokio::test]
    async fn the_daemon_is_asked_for_the_models_capabilities() {
        let (base, server) = serve_once(r#"{"capabilities":["completion","thinking"]}"#);
        let provider = ProviderConfig::Ollama {
            base_url: Some(format!("{base}/")),
        };
        assert_eq!(
            ModelReasoning::probe(&provider, "qwen3:8b").await,
            Some(ModelReasoning::OllamaThinking)
        );
        let request = server.join().unwrap();
        assert!(request.starts_with("POST /api/show "), "{request}");
        assert!(request.contains(r#""model":"qwen3:8b""#), "{request}");

        let (base, server) = serve_once(r#"{"capabilities":["completion"]}"#);
        let provider = ProviderConfig::Ollama {
            base_url: Some(base),
        };
        assert_eq!(
            ModelReasoning::probe(&provider, "llama3:8b").await,
            Some(ModelReasoning::Unknown)
        );
        server.join().unwrap();
        // No answer: nothing is known, to be asked again.
        let (base, server) = serve_status_once("404 Not Found", r#"{"error":"model not found"}"#);
        let provider = ProviderConfig::Ollama {
            base_url: Some(base),
        };
        assert_eq!(ModelReasoning::probe(&provider, "qwen3:8b").await, None);
        server.join().unwrap();
        assert_eq!(ModelReasoning::probe(&ollama(), "x").await, None);
        let anthropic = anthropic();
        assert_eq!(ModelReasoning::probe(&anthropic, "x").await, None);
    }
}
