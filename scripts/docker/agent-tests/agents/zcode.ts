import { preparePrompt } from "./prompt";
import type { AgentTestCase } from "./types";

export const zcode = {
  id: "zcode",
  version: "4.0.0",
  image: "tokn-zcode-agent-test:4.0.0",
  dockerfile: "scripts/docker/Dockerfile.zcode",
  prepare(testCase: AgentTestCase, options: { router_url: string; marker?: string }) {
    if (testCase.mode !== "api" || testCase.api !== "chat_completions") {
      throw new Error("ZCode regression cases require the Chat Completions API");
    }
    const { expected_text, prompt, fixture } = preparePrompt(testCase, options.marker);
    const modelId = testCase.upstream_model ?? testCase.model;
    const config = {
      schemaVersion: 1,
      config: {
        providerConfigRules: {
          providerRules: [{
            providerId: "tokn",
            providerName: "Tokn offline test",
            config: {
              group: "standard-personal",
              access: { type: "api-key", apiKey: "offline-fixture" },
              api: { type: "openai-chat-completions", baseUrl: `${options.router_url}${testCase.base_path}` },
              personalModelIds: [modelId],
            },
          }],
        },
        modelConfigRules: {
          providerModelRules: [{
            providerId: "tokn", modelId,
            config: { optionSpecs: { reasoningLevel: { values: ["none", "high"] } } },
          }],
          manualProviderModelRules: [],
        },
        defaultModelSelection: {
          providerId: "tokn",
          modelId,
          options: { reasoningLevel: testCase.reasoning_effort ?? "high" },
        },
      },
    };
    return {
      files: [
        { path: "provider_config.json", content: `${JSON.stringify(config, null, 2)}\n` },
        ...(fixture ? [fixture] : []),
      ],
      command: ["--prompt", prompt, "--cwd", "/workspace", "--mode", "guarded", "--output-format", "stream-json", "--no-color"],
      environment: {
        ZCODE_DATA_BASE_DIR: "/tmp/zcode",
        ZCODE_PERSONAL_PROVIDER_CONFIG_FILE: "/agent-test/provider_config.json",
        ZCODE_MODEL_TELEMETRY_ENABLED: "false",
      },
      working_dir: "/workspace",
      expected_text,
    };
  },
};
