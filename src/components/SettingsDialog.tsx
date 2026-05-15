/**
 * One-agent settings dialog with provider/model, structured output, retrieval, and execution tabs.
 */
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import {
  getHagridSettings,
  updateHagridSetting,
  testModelConnection,
  testStructuredOutput,
  listAvailableModels,
  type ConnectionTestResult,
  type StructuredOutputTestResult,
} from "../lib/tauri";

type ProviderType = "openrouter" | "ollama" | "custom";
type TabType = "agent" | "retrieval" | "execution";
type StructuredOutputMode = "auto" | "native" | "tool_call" | "prompt_json";

const PROVIDERS: { id: ProviderType; name: string }[] = [
  { id: "openrouter", name: "OpenRouter" },
  { id: "ollama", name: "Ollama (Local)" },
  { id: "custom", name: "Custom Endpoint" },
];

const STRUCTURED_OUTPUT_MODES: { id: StructuredOutputMode; name: string; description: string }[] = [
  { id: "auto", name: "Auto", description: "Let Hagrid choose the best method for the model" },
  { id: "native", name: "Native", description: "Use provider's native JSON mode if supported" },
  { id: "tool_call", name: "Tool Call", description: "Use function/tool calling for structured output" },
  { id: "prompt_json", name: "Prompt JSON", description: "Request JSON via prompt instructions" },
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

interface Props {
  open: boolean;
  onClose: () => void;
}

export function SettingsDialog({ open, onClose }: Props) {
  const qc = useQueryClient();
  const [activeTab, setActiveTab] = useState<TabType>("agent");
  const [provider, setProvider] = useState<ProviderType>("openrouter");
  const [model, setModel] = useState("openai/gpt-4o-mini");
  const [customModel] = useState("");
  const [customBaseUrl, setCustomBaseUrl] = useState("");
  const [structuredOutputMode, setStructuredOutputMode] = useState<StructuredOutputMode>("auto");
  const [retrievalEnabled, setRetrievalEnabled] = useState(true);
  const [retrievalLimit, setRetrievalLimit] = useState(8);
  const [maxParallelCellOps, setMaxParallelCellOps] = useState(4);
  const [maxRetries, setMaxRetries] = useState(3);
  const [costLimitUsd, setCostLimitUsd] = useState(10);
  const [err, setErr] = useState<string | null>(null);
  
  const [connTestStatus, setConnTestStatus] = useState<"idle" | "testing" | "success" | "error">("idle");
  const [connTestResult, setConnTestResult] = useState<ConnectionTestResult | null>(null);
  const [soTestStatus, setSoTestStatus] = useState<"idle" | "testing" | "success" | "error">("idle");
  const [soTestResult, setSoTestResult] = useState<StructuredOutputTestResult | null>(null);
  
  const [ollamaModels, setOllamaModels] = useState<string[]>([]);

  const settingsQ = useQuery({
    queryKey: ["hagridSettings"],
    queryFn: () => getHagridSettings(),
    enabled: open,
  });

  useEffect(() => {
    if (!settingsQ.data) return;
    const s = settingsQ.data;
    setProvider(s.provider as ProviderType);
    setModel(s.agentModel);
    setStructuredOutputMode(s.structuredOutputMode as StructuredOutputMode);
    setRetrievalEnabled(s.retrievalEnabledDefault);
    setRetrievalLimit(s.retrievalLimit);
    setMaxParallelCellOps(s.maxParallelCellOps);
    setMaxRetries(s.maxRetries);
    setCostLimitUsd(s.costLimitUsd);
  }, [settingsQ.data]);

  useEffect(() => {
    if (provider === "ollama" && open) {
      void listAvailableModels("ollama")
        .then(setOllamaModels)
        .catch(() => setOllamaModels([]));
    }
  }, [provider, open]);

  const saveMut = useMutation({
    mutationFn: async ({ key, value }: { key: string; value: string }) => {
      await updateHagridSetting(key, value);
    },
    onSuccess: () => {
      void qc.invalidateQueries({ queryKey: ["hagridSettings"] });
    },
    onError: (e) => setErr(e instanceof Error ? e.message : String(e)),
  });

  const saveValue = (key: string, value: string | number | boolean) => {
    const stored = typeof value === "string" ? JSON.stringify(value) : String(value);
    void saveMut.mutateAsync({ key, value: stored });
  };

  const handleTestConnection = async () => {
    setConnTestStatus("testing");
    setConnTestResult(null);
    try {
      const effectiveModel = provider === "custom" ? customModel : model;
      const result = await testModelConnection(provider, effectiveModel);
      setConnTestResult(result);
      setConnTestStatus(result.success ? "success" : "error");
    } catch (e) {
      setConnTestStatus("error");
      setConnTestResult({
        success: false,
        provider,
        model,
        message: e instanceof Error ? e.message : "Connection failed",
        latencyMs: null,
      });
    }
    setTimeout(() => setConnTestStatus("idle"), 5000);
  };

  const handleTestStructuredOutput = async () => {
    setSoTestStatus("testing");
    setSoTestResult(null);
    try {
      const effectiveModel = provider === "custom" ? customModel : model;
      const result = await testStructuredOutput(provider, effectiveModel);
      setSoTestResult(result);
      setSoTestStatus(result.success ? "success" : "error");
    } catch (e) {
      setSoTestStatus("error");
      setSoTestResult({
        success: false,
        provider,
        model,
        message: e instanceof Error ? e.message : "Test failed",
        validationStatus: "error",
        rawOutput: null,
        parsedValue: null,
      });
    }
    setTimeout(() => setSoTestStatus("idle"), 5000);
  };

  if (!open) return null;

  const models = provider === "ollama" 
    ? ollamaModels.map(m => ({ id: m, name: m }))
    : OPENROUTER_MODELS;
  const isCustomModel = !models.some(m => m.id === model);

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
            className={`settings-tab ${activeTab === "agent" ? "active" : ""}`}
            onClick={() => setActiveTab("agent")}
          >
            <AgentIcon />
            <span>Agent</span>
          </button>
          <button
            className={`settings-tab ${activeTab === "retrieval" ? "active" : ""}`}
            onClick={() => setActiveTab("retrieval")}
          >
            <RetrievalIcon />
            <span>Retrieval</span>
          </button>
          <button
            className={`settings-tab ${activeTab === "execution" ? "active" : ""}`}
            onClick={() => setActiveTab("execution")}
          >
            <ExecutionIcon />
            <span>Execution</span>
          </button>
        </div>

        {settingsQ.isLoading ? (
          <div className="settings-loading">
            <LoadingSpinner />
            <span>Loading settings...</span>
          </div>
        ) : settingsQ.isError ? (
          <p className="err">{settingsQ.error.message}</p>
        ) : activeTab === "agent" ? (
          <div className="settings-agent">
            <div className="settings-section">
              <h3>Model Configuration</h3>
              <p className="settings-section-desc">
                Configure the LLM provider and model used by the Hagrid agent.
              </p>
              
              <div className="config-row">
                <div className="config-field config-field-half">
                  <label>Provider</label>
                  <select
                    value={provider}
                    onChange={(e) => {
                      const newProvider = e.target.value as ProviderType;
                      setProvider(newProvider);
                      saveValue("provider", newProvider);
                    }}
                  >
                    {PROVIDERS.map((p) => (
                      <option key={p.id} value={p.id}>{p.name}</option>
                    ))}
                  </select>
                </div>

                <div className="config-field config-field-half">
                  <label>Model</label>
                  <select
                    value={isCustomModel ? "__custom__" : model}
                    onChange={(e) => {
                      if (e.target.value !== "__custom__") {
                        setModel(e.target.value);
                        saveValue("agent_model", e.target.value);
                      } else {
                        setModel("");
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

              {isCustomModel && (
                <div className="config-field">
                  <label>Custom Model ID</label>
                  <input
                    type="text"
                    placeholder={provider === "ollama" ? "llama3.2:latest" : "openai/gpt-4o"}
                    value={model}
                    onChange={(e) => setModel(e.target.value)}
                    onBlur={(e) => {
                      if (e.target.value) saveValue("agent_model", e.target.value);
                    }}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" && model) {
                        saveValue("agent_model", model);
                      }
                    }}
                  />
                </div>
              )}

              {provider === "custom" && (
                <div className="config-field">
                  <label>Base URL</label>
                  <input
                    type="text"
                    placeholder="https://api.example.com/v1"
                    value={customBaseUrl}
                    onChange={(e) => setCustomBaseUrl(e.target.value)}
                    onBlur={(e) => {
                      if (e.target.value) saveValue("custom_base_url", e.target.value);
                    }}
                  />
                </div>
              )}

              {provider !== "ollama" && (
                <div className="config-hint">
                  API key: set <code>OPENROUTER_API_KEY</code> environment variable
                </div>
              )}
            </div>

            <div className="settings-section">
              <h3>Structured Output</h3>
              <p className="settings-section-desc">
                How the agent requests structured JSON responses from the model.
              </p>
              
              <div className="config-field">
                <label>Mode</label>
                <select
                  value={structuredOutputMode}
                  onChange={(e) => {
                    const mode = e.target.value as StructuredOutputMode;
                    setStructuredOutputMode(mode);
                    saveValue("structured_output_mode", mode);
                  }}
                >
                  {STRUCTURED_OUTPUT_MODES.map((m) => (
                    <option key={m.id} value={m.id}>{m.name}</option>
                  ))}
                </select>
                <p className="config-hint">
                  {STRUCTURED_OUTPUT_MODES.find(m => m.id === structuredOutputMode)?.description}
                </p>
              </div>
            </div>

            <div className="settings-section">
              <h3>Connection Tests</h3>
              <div className="config-actions config-actions-col">
                <div className="test-row">
                  <button
                    className={`btn btn-test ${connTestStatus}`}
                    onClick={() => void handleTestConnection()}
                    disabled={connTestStatus === "testing"}
                  >
                    {connTestStatus === "testing" ? (
                      <>
                        <LoadingSpinner />
                        <span>Testing...</span>
                      </>
                    ) : connTestStatus === "success" ? (
                      <>
                        <CheckIcon />
                        <span>Connected</span>
                      </>
                    ) : connTestStatus === "error" ? (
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
                  {connTestResult && (
                    <span className={`test-message ${connTestStatus}`}>
                      {connTestResult.message}
                      {connTestResult.latencyMs && ` (${connTestResult.latencyMs}ms)`}
                    </span>
                  )}
                </div>

                <div className="test-row">
                  <button
                    className={`btn btn-test ${soTestStatus}`}
                    onClick={() => void handleTestStructuredOutput()}
                    disabled={soTestStatus === "testing"}
                  >
                    {soTestStatus === "testing" ? (
                      <>
                        <LoadingSpinner />
                        <span>Testing...</span>
                      </>
                    ) : soTestStatus === "success" ? (
                      <>
                        <CheckIcon />
                        <span>JSON OK</span>
                      </>
                    ) : soTestStatus === "error" ? (
                      <>
                        <ErrorIcon />
                        <span>Failed</span>
                      </>
                    ) : (
                      <>
                        <JsonIcon />
                        <span>Test Structured Output</span>
                      </>
                    )}
                  </button>
                  {soTestResult && (
                    <span className={`test-message ${soTestStatus}`}>
                      {soTestResult.message}
                    </span>
                  )}
                </div>
              </div>
            </div>
          </div>
        ) : activeTab === "retrieval" ? (
          <div className="settings-retrieval">
            <div className="settings-section">
              <h3>Context Retrieval</h3>
              <p className="settings-section-desc">
                Configure how the agent retrieves context for cell generation.
              </p>

              <div className="config-field config-checkbox">
                <label>
                  <input
                    type="checkbox"
                    checked={retrievalEnabled}
                    onChange={(e) => {
                      setRetrievalEnabled(e.target.checked);
                      saveValue("retrieval_enabled_default", e.target.checked);
                    }}
                  />
                  <span>Enable context retrieval by default</span>
                </label>
                <p className="config-hint">
                  When enabled, the agent will search indexed context sources for relevant information.
                </p>
              </div>

              <div className="config-field">
                <label>Context Chunk Limit</label>
                <input
                  type="number"
                  min={1}
                  max={50}
                  value={retrievalLimit}
                  onChange={(e) => setRetrievalLimit(Number(e.target.value))}
                  onBlur={(e) => saveValue("retrieval_limit", Number(e.target.value))}
                />
                <p className="config-hint">
                  Maximum number of context chunks to include per cell generation.
                </p>
              </div>
            </div>
          </div>
        ) : (
          <div className="settings-execution">
            <div className="settings-section">
              <h3>Cell Operations</h3>
              <p className="settings-section-desc">
                Control parallel execution and retry behavior.
              </p>

              <div className="execution-grid">
                <div className="config-field">
                  <label>Max Parallel Cell Ops</label>
                  <input
                    type="number"
                    min={1}
                    max={16}
                    value={maxParallelCellOps}
                    onChange={(e) => setMaxParallelCellOps(Number(e.target.value))}
                    onBlur={(e) => saveValue("max_parallel_cell_ops", Number(e.target.value))}
                  />
                  <p className="config-hint">Concurrent cell generations (1-16)</p>
                </div>

                <div className="config-field">
                  <label>Max Retries</label>
                  <input
                    type="number"
                    min={0}
                    max={10}
                    value={maxRetries}
                    onChange={(e) => setMaxRetries(Number(e.target.value))}
                    onBlur={(e) => saveValue("max_retries", Number(e.target.value))}
                  />
                  <p className="config-hint">Retry attempts on failure (0-10)</p>
                </div>
              </div>
            </div>

            <div className="settings-section">
              <h3>Budget</h3>
              <p className="settings-section-desc">
                Set spending limits for LLM API usage.
              </p>

              <div className="config-field">
                <label>Cost Limit (USD)</label>
                <input
                  type="number"
                  min={0}
                  step={0.5}
                  value={costLimitUsd}
                  onChange={(e) => setCostLimitUsd(Number(e.target.value))}
                  onBlur={(e) => saveValue("cost_limit_usd", Number(e.target.value))}
                />
                <p className="config-hint">
                  Maximum spend per grid. Set to 0 for unlimited.
                </p>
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
      <circle cx="12" cy="12" r="10" />
      <circle cx="12" cy="12" r="3" />
      <path d="M12 2v4M12 18v4M2 12h4M18 12h4" />
    </svg>
  );
}

function RetrievalIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <circle cx="11" cy="11" r="8" />
      <path d="M21 21l-4.35-4.35" />
      <path d="M11 8v6M8 11h6" />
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

function JsonIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
      <path d="M4 6h2a2 2 0 012 2v1a2 2 0 01-2 2H4v2h2a2 2 0 012 2v1a2 2 0 01-2 2H4" />
      <path d="M20 6h-2a2 2 0 00-2 2v1a2 2 0 002 2h2v2h-2a2 2 0 00-2 2v1a2 2 0 002 2h2" />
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
