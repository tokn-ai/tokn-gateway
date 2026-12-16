import { jsonRecord } from "./format.js";

interface ToolParameter {
  name: string;
  type: string;
  required: boolean;
  description?: string;
  choices?: string[];
}

export interface ToolDefinition {
  name?: string;
  description?: string;
  strict?: boolean;
  parameters: ToolParameter[];
  has_schema: boolean;
  members?: unknown[];
}

function text(value: unknown): value is string {
  return typeof value === "string" && value.trim().length > 0;
}

function isScalar(value: unknown) {
  return (
    value === null || ["string", "number", "boolean"].includes(typeof value)
  );
}

function typeLabel(value: unknown, depth = 0): string {
  if (value === false) return "never";
  const schema = jsonRecord(value);
  if (!schema) return "any";
  const { type, items } = schema;
  const types = (Array.isArray(type) ? type : [type]).filter(text);
  if (types.length) {
    return types
      .map((kind) =>
        kind === "array" && items != null && depth < 2
          ? `array<${typeLabel(items, depth + 1)}>`
          : kind,
      )
      .join(" | ");
  }
  const variants = schema.anyOf ?? schema.oneOf;
  if (depth < 2 && Array.isArray(variants) && variants.length) {
    return variants.map((part) => typeLabel(part, depth + 1)).join(" | ");
  }
  if (schema.properties) return "object";
  if (Array.isArray(schema.enum)) return "enum";
  return schema.$ref ? "reference" : "any";
}

export function readToolDefinition(value: unknown): ToolDefinition {
  const tool = jsonRecord(value);
  const fn = jsonRecord(tool?.function);
  const name = tool?.name ?? fn?.name;
  const description = tool?.description ?? fn?.description;
  const strict = tool?.strict ?? fn?.strict;
  const input = tool?.parameters ?? tool?.input_schema ?? fn?.parameters;
  const schema = jsonRecord(input);
  const required = new Set(
    Array.isArray(schema?.required) ? schema.required : [],
  );
  const result: ToolDefinition = {
    has_schema: !!schema || typeof input === "boolean",
    parameters: [],
  };
  // The viewer indexes a namespace once. Its tools belong to the same
  // loaded definition and have no independent message or definition index.
  if (tool?.type === "namespace" && Array.isArray(tool.tools)) {
    result.members = tool.tools;
  }
  if (text(name)) result.name = name;
  if (text(description)) result.description = description;
  if (typeof strict === "boolean") result.strict = strict;

  for (const [name, field] of Object.entries(
    jsonRecord(schema?.properties) ?? {},
  )) {
    const property = jsonRecord(field);
    const parameter: ToolParameter = {
      name,
      type: typeLabel(field),
      required: required.has(name),
    };
    if (text(property?.description)) {
      parameter.description = property.description;
    }
    const choices = property?.enum;
    if (Array.isArray(choices) && choices.length && choices.every(isScalar)) {
      parameter.choices = choices.map(String);
    }
    result.parameters.push(parameter);
  }
  return result;
}
