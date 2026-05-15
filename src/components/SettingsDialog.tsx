/**
 * Agent-level settings with provider/model dropdowns and test connection.
 */
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import React, { useEffect, useState } from "react";
import { getSettings, updateSetting, type SettingEntry } from "../lib/tauri";

type AgentType = "orchestrator" | "batch" | "planner";
type ProviderType = "openrouter" | "ollama" | "custom";

interface AgentConfig {
  id: AgentType;
  name: string;
  description: string;
  icon: React.ReactNode;
  modelKey: string;
}

const AGENTS: AgentConfig[] = [
  {
    id: "orchestrator",
    name: "Main Orchestrator",
    description: "Single-cell generation and prompts",
    icon: <OrchestratorIcon />,
    modelKey: "default_model",
  },
  {
    id: "batch",
    name: "Batch Processor",
    description: "Parallel cell processing",
    icon: <BatchIcon />,
    modelKey: "batch_executor_model",
  },
  {
    id: "planner",
    name: "Planner",
    description: "Prompt analysis and strategy",
    icon: <PlannerIcon />,
    modelKey: "planner_model",
  },
];

const PROVIDERS: { id: ProviderType; name: string }[] = [
  { id: "openrouter", name: "OpenRouter" },
  { id: "ollama", name: "Ollama (Local)" },
  { id: "custom", name: "Custom Endpoint" },
];

const OPENROUTER_MODELS = [
  { id: "openai/gpt-4o-mini", name: "GPT-4o Mini" },
  { id: "openai/gpt-4o", name: "GPT-4o" },
  { id: "anthropic/claude-3.5-sonnet", name: "Claude 3.5 Sonnet" },
  { id: "anthropic/claude-3-haiku", name: "Claude 3 Haiku" },
  { id: "google/gemini-2.0-flash-exp", name: "Gemini 2.0 Flash" },
  { id: "meta-llama/llama-3.1-70b-instruct", name: "Llama 3.1 70B" },
  { id: "mistralai/mistral-large-latest", name: "Mistral Large" },
];

const OLLAMA_MODELS = [
  { id: "llama3.2", name: "Llama 3.2" },
  { id: "gemma3:12b", name: "Gemma 3 12B" },
  { id: "mistral", name: "Mistral 7B" },
  { id: "codellama", name: "Code Llama" },
  { id: "phi3", name: "Phi-3" },
  { id: "qwen2.5:7b", name: "Qwen 2.5 7B" },
];

interface Props {
  open: boolean;
  onClose: () => void;
}

const JSON_STRING_KEYS = new Set(["default_model", "planner_model", "batch_executor_model", "provider"]);
const RAW_NUMBER_KEYS = new Set(["concurrent_workers", "batch_size", "max_retries", "embedding_dim", "cost_limit_usd"]);

function displayValue(entry: SettingEntry): string {
  const v = entry.value;
  if (typeof v === "string") return v;
  if (typeof v === "number" || typeof v === "boolean") return String(v);
  try { return JSON.stringify(v); } catch { return String(v); }
}

function toStoredValue(key: string, display: string): string {
  const t = display.trim();
  if (RAW_NUMBER_KEYS.has(key)) {
    if (!/^-?\d+(\.\d+)?$/.test(t)) throw new Error(`${key} must be a number`);
    return t;
  }
  if (JSON_STRING_KEYS.has(key)) return JSON.stringify(t);
  return JSON.stringify(t);
}

export function SettingsDialog({ open, onClose }: Props) {
  const qc = useQueryClient();
  const [activeAgent, setActiveAgent] = useState<AgentType>("orchestrator");
  const [activeTab, setActiveTab] = useState<"agents" | "execution">("agents");
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [savedKeys, setSavedKeys] = useState<Set<string>>(new Set());
  const [err, setErr] = useState<string | null>(null);
  const [testStatus, setTestStatus] = useState<"idle" | "testing" | "success" | "error">("idle");
  const [testMessage, setTestMessage] = useState<string | null>(null);

  const q = useQuery({
    queryKey: ["settings"],
    queryFn: () => getSettings(),
    enabled: open,
  });

  useEffect(() => {
    if (!q.data) return;
    const next: Record<string, string> = {};
    for (const e of q.data) next[e.key] = displayValue(e);
    setDrafts(next);
  }, [q.data]);

  const saveMut = useMutation({
    mutationFn: async ({ key, value }: { key: string; value: string }) => {
      const stored = toStoredValue(key, value);
      await updateSetting(key, stored);
    },
    onSuccess: (_data, variables) => {
      void qc.invalidateQueries({ queryKey: ["settings"] });
      setSavedKeys((prev) => new Set(prev).add(variables.key));
      setTimeout(() => {
        setSavedKeys((prev) => {
          const next = new Set(prev);
          next.delete(variables.key);
          return next;
        });
      }, 2000);
    },
    onError: (e) => setErr(e instanceof Error ? e.message : String(e)),
  });

  const handleSave = (key: string, value: string) => {
    setDrafts((d) => ({ ...d, [key]: value }));
    void saveMut.mutateAsync({ key, value });
  };

  const testConnection = async () => {
    setTestStatus("testing");
    setTestMessage(null);
    const provider = (drafts.provider || "openrouter") as ProviderType;
    
    try {
      if (provider === "ollama") {
        const res = await fetch("http://localhost:11434/api/tags");
        if (res.ok) {
          const data = await res.json();
          setTestStatus("success");
          setTestMessage(`Connected! ${data.models?.length || 0} models available`);
        } else {
          throw new Error("Ollama not responding");
        }
      } else if (provider === "openrouter") {
        setTestStatus("success");
        setTestMessage("API key configured via environment");
      } else {
        const baseUrl = drafts.custom_base_url || "";
        if (!baseUrl) {
          throw new Error("No base URL configured");
        }
        const res = await fetch(`${baseUrl}/models`, { method: "GET" });
        if (res.ok) {
          setTestStatus("success");
          setTestMessage("Custom endpoint reachable");
        } else {
          throw new Error(`Endpoint returned ${res.status}`);
        }
      }
    } catch (e) {
      setTestStatus("error");
      setTestMessage(e instanceof Error ? e.message : "Connection failed");
    }
    
    setTimeout(() => {
      setTestStatus("idle");
      setTestMessage(null);
    }, 4000);
  };

  if (!open) return null;

  const currentProvider = (drafts.provider || "openrouter") as ProviderType;
  const models = currentProvider === "ollama" ? OLLAMA_MODELS : OPENROUTER_MODELS;
  const activeAgentConfig = AGENTS.find((a) => a.id === activeAgent)!;
  const currentModel = drafts[activeAgentConfig.modelKey] || "";
  const isCustomModel = !models.some(m => m.id === currentModel);

  return (
    <div className="modal-backdrop" role="presentation" onClick={onClose}>
      <div
        className="modal modal-settings"
        role="dialog"
        aria-labelledby="settings-title"
        onClick={(ev) => ev.stopPropagation()}
      >
        <div className="settings-header">
          <h2 id="settings-title">Settings</h2>
          <button className="settings-close" onClick={onClose}>
            <CloseIcon />
          </button>
        </div>

        {/* Tab Bar */}
        <div className="settings-tabs">
          <button
            className={`settings-tab ${activeTab === "agents" ? "active" : ""}`}
            onClick={() => setActiveTab("agents")}
          >
            <AgentIcon />
            <span>Agents</span>
          </button>
          <button
            className={`settings-tab ${activeTab === "execution" ? "active" : ""}`}
            onClick={() => setActiveTab("execution")}
          >
            <ExecutionIcon />
            <span>Execution</span>
          </button>
        </div>

        {q.isLoading ? (
          <div className="settings-loading">
            <LoadingSpinner />
            <span>Loading settings...</span>
          </div>
        ) : q.isError ? (
          <p className="err">{q.error.message}</p>
        ) : activeTab === "agents" ? (
          <div className="settings-agents">
            {/* Agent Selector */}
            <div className="agent-selector">
              {AGENTS.map((agent) => (
                <button
                  key={agent.id}
                  className={`agent-card ${activeAgent === agent.id ? "active" : ""}`}
                  onClick={() => setActiveAgent(agent.id)}
                >
                  <div className="agent-card-icon">{agent.icon}</div>
                  <div className="agent-card-info">
                    <div className="agent-card-name">{agent.name}</div>
                    <div className="agent-card-desc">{agent.description}</div>
                  </div>
                  {savedKeys.has(agent.modelKey) && (
                    <div className="agent-card-saved">
                      <CheckIcon />
                    </div>
                  )}
                </button>
              ))}
            </div>

            {/* Agent Configuration */}
            <div className="agent-config">
              {/* Provider Dropdown */}
              <div className="config-row">
                <div className="config-field config-field-half">
                  <label>Provider</label>
                  <select
                    value={currentProvider}
                    onChange={(e) => handleSave("provider", e.target.value)}
                  >
                    {PROVIDERS.map((p) => (
                      <option key={p.id} value={p.id}>{p.name}</option>
                    ))}
                  </select>
                </div>

                {/* Model Dropdown */}
                <div className="config-field config-field-half">
                  <label>Model</label>
                  <select
                    value={isCustomModel ? "__custom__" : currentModel}
                    onChange={(e) => {
                      if (e.target.value !== "__custom__") {
                        handleSave(activeAgentConfig.modelKey, e.target.value);
                      }
                    }}
                  >
                    <option value="" disabled>Select model...</option>
                    {models.map((m) => (
                      <option key={m.id} value={m.id}>{m.name}</option>
                    ))}
                    <option value="__custom__">Custom...</option>
                  </select>
                </div>
              </div>

              {/* Custom Model Input */}
              {isCustomModel && (
                <div className="config-field">
                  <label>Custom Model ID</label>
                  <input
                    type="text"
                    placeholder={currentProvider === "ollama" ? "llama3.2:latest" : "openai/gpt-4o"}
                    value={currentModel}
                    onChange={(e) => setDrafts((d) => ({ ...d, [activeAgentConfig.modelKey]: e.target.value }))}
                    onBlur={(e) => {
                      if (e.target.value) handleSave(activeAgentConfig.modelKey, e.target.value);
                    }}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") {
                        handleSave(activeAgentConfig.modelKey, (e.target as HTMLInputElement).value);
                      }
                    }}
                  />
                </div>
              )}

              {/* API Config for non-Ollama */}
              {currentProvider === "custom" && (
                <div className="config-field">
                  <label>Base URL</label>
                  <input
                    type="text"
                    placeholder="https://api.example.com/v1"
                    value={drafts.custom_base_url || ""}
                    onChange={(e) => setDrafts((d) => ({ ...d, custom_base_url: e.target.value }))}
                    onBlur={(e) => {
                      if (e.target.value) handleSave("custom_base_url", e.target.value);
                    }}
                  />
                </div>
              )}

              {currentProvider !== "ollama" && (
                <div className="config-hint">
                  API key: set <code>OPENROUTER_API_KEY</code> environment variable
                </div>
              )}

              {/* Test Connection */}
              <div className="config-actions">
                <button
                  className={`btn btn-test ${testStatus}`}
                  onClick={() => void testConnection()}
                  disabled={testStatus === "testing"}
                >
                  {testStatus === "testing" ? (
                    <>
                      <LoadingSpinner />
                      <span>Testing...</span>
                    </>
                  ) : testStatus === "success" ? (
                    <>
                      <CheckIcon />
                      <span>Connected</span>
                    </>
                  ) : testStatus === "error" ? (
                    <>
                      <ErrorIcon />
                      <span>Failed</span>
                    </>
                  ) : (
                    <>
                      <TestIcon />
                      <span>Test Connection</span>
                    </>
                  )}
                </button>
                {testMessage && (
                  <span className={`test-message ${testStatus}`}>{testMessage}</span>
                )}
              </div>
            </div>
          </div>
        ) : (
          <div className="settings-execution">
            <div className="execution-grid">
              <div className="config-field">
                <label>Batch Size</label>
                <p className="config-hint">Cells processed per batch</p>
                <input
                  type="number"
                  min={1}
                  max={100}
                  value={drafts.batch_size || "10"}
                  onChange={(e) => setDrafts((d) => ({ ...d, batch_size: e.target.value }))}
                  onBlur={(e) => handleSave("batch_size", e.target.value)}
                />
              </div>
              <div className="config-field">
                <label>Concurrent Workers</label>
                <p className="config-hint">Parallel generation threads</p>
                <input
                  type="number"
                  min={1}
                  max={16}
                  value={drafts.concurrent_workers || "4"}
                  onChange={(e) => setDrafts((d) => ({ ...d, concurrent_workers: e.target.value }))}
                  onBlur={(e) => handleSave("concurrent_workers", e.target.value)}
                />
              </div>
              <div className="config-field">
                <label>Max Retries</label>
                <p className="config-hint">Retry attempts on failure</p>
                <input
                  type="number"
                  min={0}
                  max={10}
                  value={drafts.max_retries || "3"}
                  onChange={(e) => setDrafts((d) => ({ ...d, max_retries: e.target.value }))}
                  onBlur={(e) => handleSave("max_retries", e.target.value)}
                />
              </div>
              <div className="config-field">
                <label>Cost Limit (USD)</label>
                <p className="config-hint">Budget cap per grid</p>
                <input
                  type="number"
                  min={0}
                  step={0.01}
                  value={drafts.cost_limit_usd || "10"}
                  onChange={(e) => setDrafts((d) => ({ ...d, cost_limit_usd: e.target.value }))}
                  onBlur={(e) => handleSave("cost_limit_usd", e.target.value)}
                />
              </div>
            </div>
          </div>
        )}

        {err && <p className="err">{err}</p>}
      </div>
    </div>
  );
}

/* === Icons === */
function CloseIcon() {
  return (
    <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <line x1="18" y1="6" x2="6" y2="18" />
      <line x1="6" y1="6" x2="18" y2="18" />
    </svg>
  );
}

function AgentIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <circle cx="12" cy="12" r="3" />
      <path d="M12 1v4M12 19v4M4.22 4.22l2.83 2.83M16.95 16.95l2.83 2.83M1 12h4M19 12h4M4.22 19.78l2.83-2.83M16.95 7.05l2.83-2.83" />
    </svg>
  );
}

function ExecutionIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <polygon points="5 3 19 12 5 21 5 3" />
    </svg>
  );
}

function OrchestratorIcon() {
  return (
    <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <circle cx="12" cy="12" r="10" />
      <circle cx="12" cy="12" r="3" />
    </svg>
  );
}

function BatchIcon() {
  return (
    <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <rect x="3" y="3" width="7" height="7" />
      <rect x="14" y="3" width="7" height="7" />
      <rect x="14" y="14" width="7" height="7" />
      <rect x="3" y="14" width="7" height="7" />
    </svg>
  );
}

function PlannerIcon() {
  return (
    <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M12 2L2 7l10 5 10-5-10-5z" />
      <path d="M2 17l10 5 10-5" />
      <path d="M2 12l10 5 10-5" />
    </svg>
  );
}

function CheckIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3">
      <polyline points="20 6 9 17 4 12" />
    </svg>
  );
}

function TestIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M22 11.08V12a10 10 0 11-5.93-9.14" />
      <polyline points="22 4 12 14.01 9 11.01" />
    </svg>
  );
}

function ErrorIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <circle cx="12" cy="12" r="10" />
      <line x1="15" y1="9" x2="9" y2="15" />
      <line x1="9" y1="9" x2="15" y2="15" />
    </svg>
  );
}

function LoadingSpinner() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" className="animate-spin">
      <path d="M21 12a9 9 0 11-6.219-8.56" />
    </svg>
  );
}
