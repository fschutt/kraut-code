use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::mpsc;

/// Default localhost port for the managed local inference server.
pub const DEFAULT_PORT: u16 = 18432;

const UV_INSTALL_URL: &str = "https://astral.sh/uv/install.sh";
const SERVER_READY_TIMEOUT: Duration = Duration::from_secs(180);
const HEALTH_POLL_INTERVAL: Duration = Duration::from_millis(500);
const HEALTH_REQUEST_TIMEOUT: Duration = Duration::from_secs(2);
const PYTORCH_CU124_INDEX: &str = "https://download.pytorch.org/whl/cu124";
const PYTORCH_ROCM62_INDEX: &str = "https://download.pytorch.org/whl/rocm6.2";
const PYTORCH_CPU_INDEX: &str = "https://download.pytorch.org/whl/cpu";

/// Lightweight OpenAI-compatible HTTP server script written to `~/.kraut/runtime/serve_hf.py`
/// for non-Mac environments when `llama-server` and `vllm` are not installed.
const SERVE_HF_SCRIPT: &str = r#"#!/usr/bin/env python3
"""Lightweight OpenAI-compatible server for HuggingFace causal LMs (managed by kraut-code)."""

import argparse
import json
import signal
import sys
import threading
import time
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import torch
from transformers import AutoModelForCausalLM, AutoTokenizer, TextIteratorStreamer


def select_device_and_dtype():
    if torch.cuda.is_available():
        dtype = torch.bfloat16 if torch.cuda.is_bf16_supported() else torch.float16
        return "cuda", dtype
    if hasattr(torch.backends, "mps") and torch.backends.mps.is_available():
        return "mps", torch.float16
    return "cpu", torch.float32


def format_prompt(tokenizer, messages):
    if hasattr(tokenizer, "apply_chat_template") and tokenizer.chat_template:
        try:
            return tokenizer.apply_chat_template(
                messages,
                tokenize=False,
                add_generation_prompt=True,
            )
        except Exception:
            pass
    parts = []
    for msg in messages:
        role = msg.get("role", "user")
        content = msg.get("content", "")
        if isinstance(content, list):
            content = "".join(
                item.get("text", "") for item in content if isinstance(item, dict)
            )
        parts.append(f"{role.capitalize()}: {content}")
    parts.append("Assistant:")
    return "\n".join(parts)


def make_handler(model_id, model, tokenizer, device):
    lock = threading.Lock()

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, fmt, *args):
            sys.stderr.write(f"[serve_hf] {fmt % args}\n")
            sys.stderr.flush()

        def _send_json(self, status, payload):
            body = json.dumps(payload).encode("utf-8")
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self):
            if self.path.startswith("/v1/models"):
                self._send_json(
                    200,
                    {
                        "object": "list",
                        "data": [
                            {
                                "id": model_id,
                                "object": "model",
                                "created": int(time.time()),
                                "owned_by": "kraut",
                            }
                        ],
                    },
                )
                return
            if self.path.startswith("/health"):
                self._send_json(200, {"status": "ok", "model": model_id})
                return
            self._send_json(404, {"error": {"message": "not found"}})

        def do_POST(self):
            if not self.path.startswith("/v1/chat/completions"):
                self._send_json(404, {"error": {"message": "not found"}})
                return

            try:
                length = int(self.headers.get("Content-Length", "0"))
                raw = self.rfile.read(length) if length > 0 else b"{}"
                req = json.loads(raw.decode("utf-8"))
            except Exception as exc:
                self._send_json(400, {"error": {"message": f"invalid json: {exc}"}})
                return

            messages = req.get("messages", [])
            max_tokens = int(req.get("max_tokens") or req.get("max_completion_tokens") or 1024)
            temperature = float(req.get("temperature", 0.7))
            top_p = float(req.get("top_p", 0.95))
            stream = bool(req.get("stream", False))

            prompt = format_prompt(tokenizer, messages)
            inputs = tokenizer(prompt, return_tensors="pt").to(device)
            prompt_tokens = int(inputs["input_ids"].shape[-1])
            gen_kwargs = {
                **inputs,
                "max_new_tokens": max_tokens,
                "do_sample": temperature > 0.0,
            }
            if temperature > 0.0:
                gen_kwargs["temperature"] = temperature
                gen_kwargs["top_p"] = top_p

            cid = f"chatcmpl-{uuid.uuid4().hex[:24]}"
            created = int(time.time())

            if stream:
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.send_header("Cache-Control", "no-cache")
                self.send_header("Connection", "close")
                self.end_headers()

                def send_event(obj):
                    data = f"data: {json.dumps(obj)}\n\n".encode("utf-8")
                    self.wfile.write(data)
                    self.wfile.flush()

                streamer = TextIteratorStreamer(
                    tokenizer, skip_prompt=True, skip_special_tokens=True
                )
                gen_kwargs["streamer"] = streamer

                with lock:
                    thread = threading.Thread(target=model.generate, kwargs=gen_kwargs)
                    thread.start()
                    send_event(
                        {
                            "id": cid,
                            "object": "chat.completion.chunk",
                            "created": created,
                            "model": model_id,
                            "choices": [
                                {
                                    "index": 0,
                                    "delta": {"role": "assistant"},
                                    "finish_reason": None,
                                }
                            ],
                        }
                    )
                    for piece in streamer:
                        if piece:
                            send_event(
                                {
                                    "id": cid,
                                    "object": "chat.completion.chunk",
                                    "created": created,
                                    "model": model_id,
                                    "choices": [
                                        {
                                            "index": 0,
                                            "delta": {"content": piece},
                                            "finish_reason": None,
                                        }
                                    ],
                                }
                            )
                    thread.join()

                send_event(
                    {
                        "id": cid,
                        "object": "chat.completion.chunk",
                        "created": created,
                        "model": model_id,
                        "choices": [
                            {"index": 0, "delta": {}, "finish_reason": "stop"}
                        ],
                    }
                )
                self.wfile.write(b"data: [DONE]\n\n")
                self.wfile.flush()
                return

            with lock:
                with torch.no_grad():
                    output = model.generate(**gen_kwargs)
            new_tokens = output[0][prompt_tokens:]
            completion_tokens = int(new_tokens.shape[-1])
            text = tokenizer.decode(new_tokens, skip_special_tokens=True)

            self._send_json(
                200,
                {
                    "id": cid,
                    "object": "chat.completion",
                    "created": created,
                    "model": model_id,
                    "choices": [
                        {
                            "index": 0,
                            "message": {"role": "assistant", "content": text},
                            "finish_reason": "stop",
                        }
                    ],
                    "usage": {
                        "prompt_tokens": prompt_tokens,
                        "completion_tokens": completion_tokens,
                        "total_tokens": prompt_tokens + completion_tokens,
                    },
                },
            )

    return Handler


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--model", required=True)
    parser.add_argument("--host", default="127.0.0.1")
    parser.add_argument("--port", type=int, default=18432)
    args = parser.parse_args()

    device, dtype = select_device_and_dtype()
    print(f"[serve_hf] loading {args.model} on device={device} dtype={dtype}", flush=True)
    tokenizer = AutoTokenizer.from_pretrained(args.model, trust_remote_code=False)
    model_kwargs = {"torch_dtype": dtype, "trust_remote_code": False}
    if device == "cuda":
        model_kwargs["device_map"] = "auto"
    model = AutoModelForCausalLM.from_pretrained(args.model, **model_kwargs)
    if device != "cuda":
        model = model.to(device)
    model.eval()

    server = ThreadingHTTPServer(
        (args.host, args.port),
        make_handler(args.model, model, tokenizer, device),
    )

    def _shutdown(_signum, _frame):
        threading.Thread(target=server.shutdown, daemon=True).start()

    signal.signal(signal.SIGTERM, _shutdown)
    signal.signal(signal.SIGINT, _shutdown)

    print(f"[serve_hf] listening on http://{args.host}:{args.port}/v1", flush=True)
    server.serve_forever()


if __name__ == "__main__":
    main()
"#;

/// Detected hardware and local inference tool availability.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HardwareInfo {
    pub platform: String,
    pub arch: String,
    pub gpu_branch: String,
    pub gpu_name: Option<String>,
    pub total_memory_gb: Option<u64>,
    pub python_version: Option<String>,
    pub uv_path: Option<PathBuf>,
    pub ollama_path: Option<PathBuf>,
    pub llama_server_path: Option<PathBuf>,
    pub mlx_server_path: Option<PathBuf>,
}

/// Persisted state of the managed local inference server (`~/.kraut/runtime/server.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalServerState {
    pub backend: String,
    pub model: String,
    pub base_url: String,
    pub port: u16,
    pub pid: u32,
    pub log_path: PathBuf,
}

/// Progress events emitted during local engine detection, installation, and startup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineProgress {
    Step { title: String },
    Diag { message: String },
    Log { line: String },
    Ready { state: LocalServerState },
}

enum LaunchBackend {
    MlxServer(PathBuf),
    LlamaServer(PathBuf),
    Vllm(PathBuf),
    TransformersScript { python: PathBuf, script: PathBuf },
}

impl LaunchBackend {
    fn name(&self) -> &'static str {
        match self {
            Self::MlxServer(_) => "mlx-lm",
            Self::LlamaServer(_) => "llama-server",
            Self::Vllm(_) => "vllm",
            Self::TransformersScript { .. } => "transformers",
        }
    }
}

/// Returns the managed local inference runtime directory (`~/.kraut/runtime/`).
pub fn runtime_dir() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".kraut")
        .join("runtime")
}

fn server_state_path(dir: &Path) -> PathBuf {
    dir.join("server.json")
}

fn server_log_path(dir: &Path) -> PathBuf {
    dir.join("server.log")
}

fn venv_dir(dir: &Path) -> PathBuf {
    dir.join("venv")
}

fn venv_bin_dir(venv: &Path) -> PathBuf {
    if cfg!(windows) {
        venv.join("Scripts")
    } else {
        venv.join("bin")
    }
}

fn venv_python_path(venv: &Path) -> PathBuf {
    let exe = if cfg!(windows) {
        "python.exe"
    } else {
        "python"
    };
    venv_bin_dir(venv).join(exe)
}

fn venv_mlx_server_path(venv: &Path) -> PathBuf {
    let exe = if cfg!(windows) {
        "mlx_lm.server.exe"
    } else {
        "mlx_lm.server"
    };
    venv_bin_dir(venv).join(exe)
}

fn serve_hf_script_path(dir: &Path) -> PathBuf {
    dir.join("serve_hf.py")
}

fn display_path(path: &Path) -> String {
    if let Some(home) = dirs::home_dir()
        && let Ok(rel) = path.strip_prefix(&home)
    {
        return format!("~/{}", rel.display());
    }
    path.display().to_string()
}

fn normalized_arch() -> String {
    match std::env::consts::ARCH {
        "aarch64" => "arm64".to_string(),
        other => other.to_string(),
    }
}

fn run_read_only(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if text.is_empty() { None } else { Some(text) }
}

fn find_executable(name: &str, extra_candidates: &[PathBuf]) -> Option<PathBuf> {
    if let Some(found) = find_on_path(name) {
        return Some(found);
    }
    for candidate in extra_candidates {
        if candidate.is_file() {
            return Some(candidate.clone());
        }
    }
    None
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    let lookup_cmd = if cfg!(windows) { "where" } else { "which" };
    let out = run_read_only(lookup_cmd, &[name])?;
    let first = out.lines().next()?.trim();
    if first.is_empty() {
        return None;
    }
    let path = PathBuf::from(first);
    if path.is_file() { Some(path) } else { None }
}

fn detect_python_version() -> Option<String> {
    for bin in ["python3", "python"] {
        let output = Command::new(bin)
            .arg("--version")
            .stdin(Stdio::null())
            .output()
            .ok();
        let Some(output) = output else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let raw = if stdout.trim().is_empty() {
            stderr.trim()
        } else {
            stdout.trim()
        };
        if let Some(ver) = raw
            .strip_prefix("Python ")
            .or_else(|| raw.strip_prefix("python "))
        {
            return Some(ver.trim().to_string());
        }
        if !raw.is_empty() {
            return Some(raw.to_string());
        }
    }
    None
}

fn detect_total_memory_gb() -> Option<u64> {
    if cfg!(target_os = "macos") {
        let raw = run_read_only("sysctl", &["-n", "hw.memsize"])?;
        let bytes: u64 = raw.trim().parse().ok()?;
        return Some(bytes / (1024 * 1024 * 1024));
    }
    if cfg!(target_os = "linux") {
        let content = fs::read_to_string("/proc/meminfo").ok()?;
        for line in content.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
                return Some(kb / (1024 * 1024));
            }
        }
    }
    None
}

fn detect_gpu(platform: &str, arch: &str) -> (String, Option<String>) {
    if platform == "macos" && arch == "arm64" {
        let chip = run_read_only("sysctl", &["-n", "machdep.cpu.brand_string"]);
        return ("mac".to_string(), chip);
    }

    if let Some(cuda_name) =
        run_read_only("nvidia-smi", &["--query-gpu=name", "--format=csv,noheader"])
        && let Some(first) = cuda_name.lines().next()
    {
        let name = first.trim();
        if !name.is_empty() {
            return ("cuda".to_string(), Some(name.to_string()));
        }
    }

    if let Some(rocm) = run_read_only("rocminfo", &[]) {
        let mut gpu_name = None;
        for line in rocm.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("Marketing Name:") {
                let candidate = rest.trim();
                if !candidate.is_empty() && !candidate.to_ascii_lowercase().contains("cpu") {
                    gpu_name = Some(candidate.to_string());
                    break;
                }
            }
        }
        return ("rocm".to_string(), gpu_name);
    }

    ("cpu".to_string(), None)
}

fn locate_uv() -> Option<PathBuf> {
    let mut extras = Vec::new();
    if let Some(home) = dirs::home_dir() {
        let exe = if cfg!(windows) { "uv.exe" } else { "uv" };
        extras.push(home.join(".local").join("bin").join(exe));
        extras.push(home.join(".cargo").join("bin").join(exe));
    }
    if !cfg!(windows) {
        extras.push(PathBuf::from("/opt/homebrew/bin/uv"));
        extras.push(PathBuf::from("/usr/local/bin/uv"));
    }
    find_executable("uv", &extras)
}

/// Detects platform, GPU acceleration branch, memory, and installed local inference tools.
pub fn detect_hardware() -> HardwareInfo {
    let platform = std::env::consts::OS.to_string();
    let arch = normalized_arch();
    let (gpu_branch, gpu_name) = detect_gpu(&platform, &arch);
    let total_memory_gb = detect_total_memory_gb();
    let python_version = detect_python_version();
    let uv_path = locate_uv();

    let ollama_extras = if cfg!(windows) {
        Vec::new()
    } else {
        vec![
            PathBuf::from("/opt/homebrew/bin/ollama"),
            PathBuf::from("/usr/local/bin/ollama"),
        ]
    };
    let ollama_path = find_executable("ollama", &ollama_extras);

    let mut llama_extras = if cfg!(windows) {
        Vec::new()
    } else {
        vec![
            PathBuf::from("/opt/homebrew/bin/llama-server"),
            PathBuf::from("/usr/local/bin/llama-server"),
        ]
    };
    if let Some(home) = dirs::home_dir() {
        llama_extras.push(
            home.join(".unsloth")
                .join("llama.cpp")
                .join("build")
                .join("bin")
                .join("llama-server"),
        );
    }
    let llama_server_path = find_executable("llama-server", &llama_extras);

    let managed_mlx = venv_mlx_server_path(&venv_dir(&runtime_dir()));
    let unsloth_mlx =
        dirs::home_dir().map(|h| venv_mlx_server_path(&h.join(".unsloth/studio/unsloth_studio")));
    let mlx_server_path = if managed_mlx.is_file() {
        Some(managed_mlx)
    } else if let Some(p) = unsloth_mlx.filter(|p| p.is_file()) {
        Some(p)
    } else {
        find_executable("mlx_lm.server", &[])
    };

    HardwareInfo {
        platform,
        arch,
        gpu_branch,
        gpu_name,
        total_memory_gb,
        python_version,
        uv_path,
        ollama_path,
        llama_server_path,
        mlx_server_path,
    }
}

/// Resolves friendly HuggingFace model aliases to platform-appropriate repositories.
///
/// Full repository identifiers containing `/` (for example `google/gemma-3-4b-it` or
/// `mlx-community/Qwen3-8B-4bit`) are returned as-is.
pub fn resolve_hf_model(raw: &str, gpu_branch: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.contains('/') {
        return trimmed.to_string();
    }

    let is_mac = gpu_branch == "mac";
    let resolved = match trimmed.to_ascii_lowercase().as_str() {
        "gemma" | "gemma3" | "gemma-3" => {
            if is_mac {
                "mlx-community/gemma-3-4b-it-4bit"
            } else {
                "google/gemma-3-4b-it"
            }
        }
        "gemma-12b" | "gemma3-12b" => {
            if is_mac {
                "mlx-community/gemma-3-12b-it-4bit"
            } else {
                "google/gemma-3-12b-it"
            }
        }
        "gemma-27b" | "gemma3-27b" => {
            if is_mac {
                "mlx-community/gemma-3-27b-it-4bit"
            } else {
                "google/gemma-3-27b-it"
            }
        }
        "qwen" | "qwen3" | "qwen3-8b" => {
            if is_mac {
                "mlx-community/Qwen3-8B-4bit"
            } else {
                "Qwen/Qwen3-8B"
            }
        }
        "qwen3-coder" => {
            if is_mac {
                "mlx-community/Qwen3-Coder-30B-A3B-Instruct-4bit"
            } else {
                "Qwen/Qwen3-Coder-30B-A3B-Instruct"
            }
        }
        "llama" | "llama3.2" => {
            if is_mac {
                "mlx-community/Llama-3.2-3B-Instruct-4bit"
            } else {
                "meta-llama/Llama-3.2-3B-Instruct"
            }
        }
        "deepseek" | "deepseek-r1" => {
            if is_mac {
                "mlx-community/DeepSeek-R1-Distill-Qwen-7B-4bit"
            } else {
                "deepseek-ai/DeepSeek-R1-Distill-Qwen-7B"
            }
        }
        "mistral" => {
            if is_mac {
                "mlx-community/Mistral-7B-Instruct-v0.3-4bit"
            } else {
                "mistralai/Mistral-7B-Instruct-v0.3"
            }
        }
        _ => return trimmed.to_string(),
    };

    resolved.to_string()
}

fn format_diag_line(hw: &HardwareInfo) -> String {
    let mem = hw
        .total_memory_gb
        .map(|gb| gb.to_string())
        .unwrap_or_else(|| "unknown".to_string());
    let python = hw.python_version.as_deref().unwrap_or("missing");
    let uv = if hw.uv_path.is_some() {
        "ok"
    } else {
        "missing"
    };
    let mlx = if hw.mlx_server_path.is_some() {
        "ok"
    } else {
        "missing"
    };
    let llama = if hw.llama_server_path.is_some() {
        "ok"
    } else {
        "missing"
    };
    let ollama = if hw.ollama_path.is_some() {
        "ok"
    } else {
        "missing"
    };
    format!(
        "platform={} arch={} gpu_branch={} memory_gb={} python={} uv={} mlx={} llama_server={} ollama={}",
        hw.platform, hw.arch, hw.gpu_branch, mem, python, uv, mlx, llama, ollama
    )
}

/// Formats an Unsloth-style hardware and dependency diagnostic summary.
pub fn format_diagnostics(hw: &HardwareInfo) -> String {
    let fmt_opt_path = |p: &Option<PathBuf>| -> String {
        p.as_deref()
            .map(display_path)
            .unwrap_or_else(|| "not found".to_string())
    };
    let memory = hw
        .total_memory_gb
        .map(|gb| format!("{gb} GB"))
        .unwrap_or_else(|| "unknown".to_string());
    let gpu = hw.gpu_name.as_deref().unwrap_or("none detected");
    let python = hw.python_version.as_deref().unwrap_or("not found");

    format!(
        "  Kraut Local Engine Diagnostics\n\
         \x20 ────────────────────────────────────────────────────\n\
         \x20 {:<15}{}\n\
         \x20 {:<15}{}\n\
         \x20 {:<15}{}\n\
         \x20 {:<15}{}\n\
         \x20 {:<15}{}\n\
         \x20 {:<15}{}\n\
         \x20 {:<15}{}\n\
         \x20 {:<15}{}\n\
         \x20 {:<15}{}\n\
         \x20 {:<15}{}\n\
         [DIAG] {}",
        "platform",
        hw.platform,
        "arch",
        hw.arch,
        "gpu_branch",
        hw.gpu_branch,
        "gpu",
        gpu,
        "memory",
        memory,
        "python",
        python,
        "uv",
        fmt_opt_path(&hw.uv_path),
        "ollama",
        fmt_opt_path(&hw.ollama_path),
        "llama-server",
        fmt_opt_path(&hw.llama_server_path),
        "mlx_lm.server",
        fmt_opt_path(&hw.mlx_server_path),
        format_diag_line(hw),
    )
}

fn is_pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(unix)]
    {
        Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        false
    }
}

fn read_server_state_in(dir: &Path) -> Option<LocalServerState> {
    let path = server_state_path(dir);
    let content = fs::read_to_string(path).ok()?;
    serde_json::from_str(&content).ok()
}

fn read_server_status_in(dir: &Path) -> Option<LocalServerState> {
    let state = read_server_state_in(dir)?;
    if is_pid_alive(state.pid) {
        Some(state)
    } else {
        None
    }
}

/// Returns the currently running managed local server state if its PID is still alive.
pub fn server_status() -> Option<LocalServerState> {
    read_server_status_in(&runtime_dir())
}

/// Stops the managed local inference server (`kill -TERM`) and removes `server.json`.
///
/// Returns `Ok(true)` if a running process was signaled, or `Ok(false)` if no managed server was active.
pub fn stop_server() -> anyhow::Result<bool> {
    let dir = runtime_dir();
    let state_path = server_state_path(&dir);
    let Some(state) = read_server_state_in(&dir) else {
        if state_path.exists() {
            let _ = fs::remove_file(&state_path);
        }
        return Ok(false);
    };

    let was_alive = is_pid_alive(state.pid);
    if was_alive {
        #[cfg(unix)]
        {
            let status = Command::new("kill")
                .args(["-TERM", &state.pid.to_string()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .with_context(|| format!("failed to send SIGTERM to pid {}", state.pid))?;
            if !status.success() && is_pid_alive(state.pid) {
                bail!(
                    "failed to terminate local server process (pid {})",
                    state.pid
                );
            }
        }
        #[cfg(not(unix))]
        {
            let _ = Command::new("taskkill")
                .args(["/PID", &state.pid.to_string(), "/T", "/F"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }

    if state_path.exists() {
        fs::remove_file(&state_path).with_context(|| {
            format!(
                "failed to remove server state file '{}'",
                state_path.display()
            )
        })?;
    }

    Ok(was_alive)
}

fn save_server_state(dir: &Path, state: &LocalServerState) -> anyhow::Result<()> {
    fs::create_dir_all(dir)
        .with_context(|| format!("failed to create runtime directory '{}'", dir.display()))?;
    let path = server_state_path(dir);
    let json = serde_json::to_string_pretty(state).context("failed to serialize server state")?;
    fs::write(&path, json)
        .with_context(|| format!("failed to write server state '{}'", path.display()))?;
    Ok(())
}

fn pick_available_port(preferred: u16) -> anyhow::Result<u16> {
    if let Ok(listener) = TcpListener::bind(("127.0.0.1", preferred)) {
        let port = listener.local_addr()?.port();
        drop(listener);
        return Ok(port);
    }
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .context("failed to bind localhost port for local inference server")?;
    let port = listener.local_addr()?.port();
    drop(listener);
    Ok(port)
}

async fn check_server_healthy(base_url: &str) -> bool {
    let url = format!("{}/models", base_url.trim_end_matches('/'));
    crate::ensure_tls_provider();
    let client = match reqwest::Client::builder()
        .timeout(HEALTH_REQUEST_TIMEOUT)
        .build()
    {
        Ok(c) => c,
        Err(_) => return false,
    };
    match client.get(&url).send().await {
        Ok(resp) => resp.status().is_success(),
        Err(_) => false,
    }
}

fn emit_platform_banner<F>(hw: &HardwareInfo, on_progress: &mut F)
where
    F: FnMut(EngineProgress) + Send,
{
    on_progress(EngineProgress::Step {
        title: "Detecting platform".to_string(),
    });
    on_progress(EngineProgress::Log {
        line: format!("  {:<15}{}", "platform", hw.platform),
    });
    on_progress(EngineProgress::Diag {
        message: format_diag_line(hw),
    });
    on_progress(EngineProgress::Step {
        title: "Checking system dependencies".to_string(),
    });
    if hw.uv_path.is_some() && hw.python_version.is_some() {
        on_progress(EngineProgress::Log {
            line: format!("  {:<15}all system dependencies found", "deps"),
        });
    } else {
        let mut missing = Vec::new();
        if hw.python_version.is_none() {
            missing.push("python3");
        }
        if hw.uv_path.is_none() {
            missing.push("uv");
        }
        on_progress(EngineProgress::Log {
            line: format!("  {:<15}missing: {}", "deps", missing.join(", ")),
        });
    }
}

async fn run_command_streaming<F>(
    cmd: &mut tokio::process::Command,
    label: &str,
    on_progress: &mut F,
) -> anyhow::Result<()>
where
    F: FnMut(EngineProgress) + Send,
{
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .with_context(|| format!("failed to spawn '{label}'"))?;

    let (tx, mut rx) = mpsc::unbounded_channel::<String>();

    let stdout_task = child.stdout.take().map(|stdout| {
        let tx = tx.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let _ = tx.send(line);
            }
        })
    });
    let stderr_task = child.stderr.take().map(|stderr| {
        let tx = tx.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let _ = tx.send(line);
            }
        })
    });
    drop(tx);

    while let Some(line) = rx.recv().await {
        on_progress(EngineProgress::Log { line });
    }

    if let Some(t) = stdout_task {
        let _ = t.await;
    }
    if let Some(t) = stderr_task {
        let _ = t.await;
    }

    let status = child
        .wait()
        .await
        .with_context(|| format!("failed while waiting for '{label}'"))?;
    if !status.success() {
        bail!("'{label}' exited with status {status}");
    }
    Ok(())
}

async fn ensure_uv<F>(hw: &HardwareInfo, on_progress: &mut F) -> anyhow::Result<PathBuf>
where
    F: FnMut(EngineProgress) + Send,
{
    if let Some(path) = &hw.uv_path {
        on_progress(EngineProgress::Log {
            line: format!("  {:<15}{}", "uv", display_path(path)),
        });
        return Ok(path.clone());
    }

    on_progress(EngineProgress::Step {
        title: "Installing uv package manager".to_string(),
    });

    if cfg!(windows) {
        let mut cmd = tokio::process::Command::new("powershell");
        cmd.args([
            "-ExecutionPolicy",
            "ByPass",
            "-c",
            "irm https://astral.sh/uv/install.ps1 | iex",
        ]);
        run_command_streaming(&mut cmd, "install uv", on_progress).await?;
    } else {
        let script = format!("curl -LsSf {UV_INSTALL_URL} | sh");
        let mut cmd = tokio::process::Command::new("sh");
        cmd.args(["-c", &script]);
        run_command_streaming(&mut cmd, "install uv", on_progress).await?;
    }

    locate_uv().context("uv was installed but could not be located on PATH or in ~/.local/bin")
}

async fn ensure_venv<F>(uv_path: &Path, venv: &Path, on_progress: &mut F) -> anyhow::Result<PathBuf>
where
    F: FnMut(EngineProgress) + Send,
{
    on_progress(EngineProgress::Step {
        title: "Creating virtual environment".to_string(),
    });

    if let Some(parent) = venv.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create directory '{}'", parent.display()))?;
    }

    let python = venv_python_path(venv);
    if !python.is_file() {
        let mut cmd = tokio::process::Command::new(uv_path);
        cmd.arg("venv").arg(venv);
        run_command_streaming(&mut cmd, "uv venv", on_progress).await?;
    }

    on_progress(EngineProgress::Log {
        line: format!("  {:<15}{}", "venv", display_path(venv)),
    });
    Ok(python)
}

fn ensure_serve_hf_script(dir: &Path) -> anyhow::Result<PathBuf> {
    fs::create_dir_all(dir)
        .with_context(|| format!("failed to create runtime directory '{}'", dir.display()))?;
    let path = serve_hf_script_path(dir);
    let needs_write = fs::read_to_string(&path)
        .map(|existing| existing != SERVE_HF_SCRIPT)
        .unwrap_or(true);
    if needs_write {
        fs::write(&path, SERVE_HF_SCRIPT)
            .with_context(|| format!("failed to write '{}'", path.display()))?;
    }
    Ok(path)
}

async fn install_local_runtime_inner<F>(
    hw: &HardwareInfo,
    on_progress: &mut F,
) -> anyhow::Result<PathBuf>
where
    F: FnMut(EngineProgress) + Send,
{
    let dir = runtime_dir();
    let venv = venv_dir(&dir);
    let uv_path = ensure_uv(hw, on_progress).await?;
    let python = ensure_venv(&uv_path, &venv, on_progress).await?;

    if hw.gpu_branch == "mac" {
        on_progress(EngineProgress::Step {
            title: "Installing mlx-lm runtime".to_string(),
        });
        let mut cmd = tokio::process::Command::new(&uv_path);
        cmd.args(["pip", "install", "--python"])
            .arg(&python)
            .arg("mlx-lm");
        run_command_streaming(&mut cmd, "uv pip install mlx-lm", on_progress).await?;
    } else {
        on_progress(EngineProgress::Step {
            title: format!("Installing transformers + torch ({})", hw.gpu_branch),
        });
        let torch_index = match hw.gpu_branch.as_str() {
            "cuda" => PYTORCH_CU124_INDEX,
            "rocm" => PYTORCH_ROCM62_INDEX,
            _ => PYTORCH_CPU_INDEX,
        };
        on_progress(EngineProgress::Diag {
            message: format!("torch_index={torch_index}"),
        });

        let mut torch_cmd = tokio::process::Command::new(&uv_path);
        torch_cmd
            .args(["pip", "install", "--python"])
            .arg(&python)
            .args(["torch", "--index-url", torch_index]);
        run_command_streaming(&mut torch_cmd, "uv pip install torch", on_progress).await?;

        let mut hf_cmd = tokio::process::Command::new(&uv_path);
        hf_cmd
            .args(["pip", "install", "--python"])
            .arg(&python)
            .args(["transformers", "accelerate"]);
        run_command_streaming(
            &mut hf_cmd,
            "uv pip install transformers accelerate",
            on_progress,
        )
        .await?;

        let _ = ensure_serve_hf_script(&dir)?;
    }

    Ok(venv)
}

/// Explicitly installs or updates `~/.kraut/runtime/venv` with Unsloth-style progress streaming.
pub async fn install_local_runtime<F>(mut on_progress: F) -> anyhow::Result<PathBuf>
where
    F: FnMut(EngineProgress) + Send,
{
    let hw = detect_hardware();
    emit_platform_banner(&hw, &mut on_progress);
    install_local_runtime_inner(&hw, &mut on_progress).await
}

fn python_has_module(python: &Path, module: &str) -> bool {
    if !python.is_file() {
        return false;
    }
    let expr = format!("import {module}");
    Command::new(python)
        .args(["-c", &expr])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn tail_new_log_lines<F>(log_path: &Path, offset: &mut u64, on_progress: &mut F)
where
    F: FnMut(EngineProgress) + Send,
{
    let Ok(mut file) = File::open(log_path) else {
        return;
    };
    let Ok(meta) = file.metadata() else {
        return;
    };
    if meta.len() <= *offset {
        return;
    }
    if file.seek(SeekFrom::Start(*offset)).is_err() {
        return;
    }
    let mut buf = String::new();
    if file.read_to_string(&mut buf).is_ok() {
        *offset = meta.len();
        for line in buf.lines() {
            let trimmed = line.trim_end();
            if !trimmed.is_empty() {
                on_progress(EngineProgress::Log {
                    line: trimmed.to_string(),
                });
            }
        }
    }
}

fn read_log_tail(log_path: &Path, max_lines: usize) -> String {
    let Ok(content) = fs::read_to_string(log_path) else {
        return String::new();
    };
    let lines: Vec<&str> = content.lines().collect();
    let start = lines.len().saturating_sub(max_lines);
    lines[start..].join("\n")
}

async fn resolve_launch_backend<F>(
    hw: &HardwareInfo,
    dir: &Path,
    auto_install: bool,
    on_progress: &mut F,
) -> anyhow::Result<LaunchBackend>
where
    F: FnMut(EngineProgress) + Send,
{
    if hw.gpu_branch == "mac" {
        if let Some(mlx) = &hw.mlx_server_path {
            return Ok(LaunchBackend::MlxServer(mlx.clone()));
        }
        if !auto_install {
            bail!(
                "mlx_lm.server is not installed. Run `kraut engine install` or pass `--auto-install` to install it into ~/.kraut/runtime/venv."
            );
        }
        let venv = install_local_runtime_inner(hw, on_progress).await?;
        let mlx = venv_mlx_server_path(&venv);
        if mlx.is_file() {
            return Ok(LaunchBackend::MlxServer(mlx));
        }
        if let Some(found) = find_executable("mlx_lm.server", &[]) {
            return Ok(LaunchBackend::MlxServer(found));
        }
        bail!(
            "installed mlx-lm into {}, but `mlx_lm.server` was not found",
            display_path(&venv)
        );
    }

    if let Some(llama) = &hw.llama_server_path {
        return Ok(LaunchBackend::LlamaServer(llama.clone()));
    }

    let venv = venv_dir(dir);
    let python = venv_python_path(&venv);
    if python_has_module(&python, "vllm") {
        return Ok(LaunchBackend::Vllm(python));
    }
    if python_has_module(&python, "transformers") && python_has_module(&python, "torch") {
        let script = ensure_serve_hf_script(dir)?;
        return Ok(LaunchBackend::TransformersScript { python, script });
    }

    if !auto_install {
        bail!(
            "no local inference backend found (checked llama-server, vllm, and transformers in ~/.kraut/runtime/venv). Run `kraut engine install` or pass `--auto-install`."
        );
    }

    let venv = install_local_runtime_inner(hw, on_progress).await?;
    let python = venv_python_path(&venv);
    let script = ensure_serve_hf_script(dir)?;
    Ok(LaunchBackend::TransformersScript { python, script })
}

/// Ensures a local OpenAI-compatible inference server is running for the given HuggingFace model
/// spec or friendly alias, installing the runtime first if `auto_install` is true.
pub async fn ensure_hf_server<F>(
    model_spec: &str,
    auto_install: bool,
    mut on_progress: F,
) -> anyhow::Result<LocalServerState>
where
    F: FnMut(EngineProgress) + Send,
{
    let hw = detect_hardware();
    emit_platform_banner(&hw, &mut on_progress);

    let resolved_model = resolve_hf_model(model_spec, &hw.gpu_branch);
    on_progress(EngineProgress::Diag {
        message: format!("model={resolved_model}"),
    });

    if let Some(existing) = server_status()
        && existing.model == resolved_model
        && check_server_healthy(&existing.base_url).await
    {
        on_progress(EngineProgress::Log {
            line: format!("  {:<15}{}", "endpoint", existing.base_url),
        });
        on_progress(EngineProgress::Diag {
            message: format!(
                "reusing running {} server (pid={})",
                existing.backend, existing.pid
            ),
        });
        on_progress(EngineProgress::Ready {
            state: existing.clone(),
        });
        return Ok(existing);
    }

    let dir = runtime_dir();
    let backend = resolve_launch_backend(&hw, &dir, auto_install, &mut on_progress).await?;

    // Avoid leaving a previous managed model occupying memory/VRAM.
    if server_status().is_some() {
        let _ = stop_server();
    }

    fs::create_dir_all(&dir)
        .with_context(|| format!("failed to create runtime directory '{}'", dir.display()))?;
    let port = pick_available_port(DEFAULT_PORT)?;
    let base_url = format!("http://127.0.0.1:{port}/v1");
    let log_path = server_log_path(&dir);

    on_progress(EngineProgress::Step {
        title: "Starting local inference server".to_string(),
    });
    on_progress(EngineProgress::Log {
        line: format!("  {:<15}{}", "backend", backend.name()),
    });
    on_progress(EngineProgress::Log {
        line: format!("  {:<15}{}", "endpoint", base_url),
    });
    on_progress(EngineProgress::Log {
        line: format!("  {:<15}{}", "log", display_path(&log_path)),
    });

    let stdout_file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&log_path)
        .with_context(|| format!("failed to open server log '{}'", log_path.display()))?;
    let stderr_file = stdout_file
        .try_clone()
        .context("failed to clone server log handle")?;

    let mut cmd = match &backend {
        LaunchBackend::MlxServer(exe) => {
            let mut c = Command::new(exe);
            c.args([
                "--model",
                &resolved_model,
                "--host",
                "127.0.0.1",
                "--port",
                &port.to_string(),
            ]);
            c
        }
        LaunchBackend::LlamaServer(exe) => {
            let mut c = Command::new(exe);
            c.args([
                "-hf",
                &resolved_model,
                "--host",
                "127.0.0.1",
                "--port",
                &port.to_string(),
            ]);
            c
        }
        LaunchBackend::Vllm(python) => {
            let mut c = Command::new(python);
            c.args([
                "-m",
                "vllm.entrypoints.openai.api_server",
                "--model",
                &resolved_model,
                "--host",
                "127.0.0.1",
                "--port",
                &port.to_string(),
            ]);
            c
        }
        LaunchBackend::TransformersScript { python, script } => {
            let mut c = Command::new(python);
            c.arg(script).args([
                "--model",
                &resolved_model,
                "--host",
                "127.0.0.1",
                "--port",
                &port.to_string(),
            ]);
            c
        }
    };

    cmd.stdin(Stdio::null())
        .stdout(Stdio::from(stdout_file))
        .stderr(Stdio::from(stderr_file));

    let mut child = cmd
        .spawn()
        .with_context(|| format!("failed to start '{}' local server", backend.name()))?;

    let state = LocalServerState {
        backend: backend.name().to_string(),
        model: resolved_model.clone(),
        base_url: base_url.clone(),
        port,
        pid: child.id(),
        log_path: log_path.clone(),
    };
    save_server_state(&dir, &state)?;

    let deadline = Instant::now() + SERVER_READY_TIMEOUT;
    let mut log_offset = 0u64;

    loop {
        tail_new_log_lines(&log_path, &mut log_offset, &mut on_progress);

        if check_server_healthy(&base_url).await {
            on_progress(EngineProgress::Ready {
                state: state.clone(),
            });
            return Ok(state);
        }

        if let Some(exit_status) = child.try_wait().context("failed to poll server process")? {
            let _ = fs::remove_file(server_state_path(&dir));
            let tail = read_log_tail(&log_path, 20);
            if tail.is_empty() {
                bail!(
                    "local {} server exited prematurely with status {exit_status} (log: {})",
                    state.backend,
                    log_path.display()
                );
            }
            bail!(
                "local {} server exited prematurely with status {exit_status} (log: {})\n{tail}",
                state.backend,
                log_path.display()
            );
        }

        if Instant::now() >= deadline {
            let tail = read_log_tail(&log_path, 20);
            if tail.is_empty() {
                bail!(
                    "timed out waiting for local {} server at {base_url} after {}s (log: {})",
                    state.backend,
                    SERVER_READY_TIMEOUT.as_secs(),
                    log_path.display()
                );
            }
            bail!(
                "timed out waiting for local {} server at {base_url} after {}s (log: {})\n{tail}",
                state.backend,
                SERVER_READY_TIMEOUT.as_secs(),
                log_path.display()
            );
        }

        tokio::time::sleep(HEALTH_POLL_INTERVAL).await;
    }
}

/// Local downloaded model discovered under Unsloth, HuggingFace cache, or LM Studio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredLocalModel {
    pub id: String,
    pub source: String,
    pub path: PathBuf,
    /// `"gguf"` for a `.gguf` file or `"hf_dir"` for a directory with `config.json`.
    pub kind: String,
}

/// Scan `~/.unsloth/`, `~/.cache/huggingface/hub/`, and `~/.lmstudio/models/`
/// (bounded depth) for locally downloaded GGUF files and HuggingFace model folders.
pub fn discover_local_models() -> Vec<DiscoveredLocalModel> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    let roots = [
        ("unsloth", home.join(".unsloth").join("models")),
        (
            "unsloth",
            home.join(".unsloth").join("studio").join("models"),
        ),
        (
            "hf-cache",
            home.join(".cache").join("huggingface").join("hub"),
        ),
        ("lmstudio", home.join(".lmstudio").join("models")),
    ];

    let mut found = Vec::new();
    for (source, root) in roots {
        if !root.is_dir() {
            continue;
        }
        scan_local_model_dir(source, &root, 0, &mut found);
    }
    found.sort_by(|a, b| a.id.cmp(&b.id));
    found.dedup_by(|a, b| a.path == b.path);
    found
}

fn scan_local_model_dir(
    source: &str,
    dir: &Path,
    depth: usize,
    out: &mut Vec<DiscoveredLocalModel>,
) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if p.is_file()
            && p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("gguf"))
        {
            out.push(DiscoveredLocalModel {
                id: name,
                source: source.to_string(),
                path: p,
                kind: "gguf".to_string(),
            });
        } else if p.is_dir() {
            if matches!(
                name.as_str(),
                "venv" | "lib" | "bin" | "node_modules" | ".git" | "cache"
            ) {
                continue;
            }
            if source == "hf-cache" && name.starts_with("models--") {
                let repo = name.trim_start_matches("models--").replace("--", "/");
                out.push(DiscoveredLocalModel {
                    id: repo,
                    source: source.to_string(),
                    path: p,
                    kind: "hf_dir".to_string(),
                });
                continue;
            }
            if p.join("config.json").is_file() {
                out.push(DiscoveredLocalModel {
                    id: name,
                    source: source.to_string(),
                    path: p,
                    kind: "hf_dir".to_string(),
                });
                continue;
            }
            scan_local_model_dir(source, &p, depth + 1, out);
        }
    }
}

/// Resolve a direct model filepath (`/path/to/model.gguf`, `~/...`, `./model-dir`)
/// or an `unsloth:<name>` selector into a verified local filesystem path.
pub fn resolve_local_model_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if let Some(name) = trimmed
        .strip_prefix("unsloth:")
        .or_else(|| trimmed.strip_prefix("unsloth/"))
    {
        let needle = name.trim().to_ascii_lowercase();
        return discover_local_models()
            .into_iter()
            .find(|m| m.source == "unsloth" && m.id.to_ascii_lowercase().contains(&needle))
            .map(|m| m.path);
    }

    let expanded = if let Some(rest) = trimmed.strip_prefix("~/") {
        dirs::home_dir().map(|h| h.join(rest))?
    } else {
        PathBuf::from(trimmed)
    };
    if expanded.is_file()
        && expanded
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("gguf"))
    {
        return Some(expanded);
    }
    if expanded.is_dir() && expanded.join("config.json").is_file() {
        return Some(expanded);
    }
    None
}

/// Start a managed OpenAI-compatible server directly from a local `.gguf` file
/// (via `llama-server`) or local HuggingFace directory (via `ensure_hf_server`).
pub async fn ensure_local_path_server<F>(
    path: &Path,
    auto_install: bool,
    mut on_progress: F,
) -> anyhow::Result<LocalServerState>
where
    F: FnMut(EngineProgress) + Send,
{
    let is_gguf = path.is_file()
        && path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("gguf"));
    if !is_gguf {
        return ensure_hf_server(&path.display().to_string(), auto_install, on_progress).await;
    }

    let hw = detect_hardware();
    on_progress(EngineProgress::Step {
        title: format!("Starting llama-server for {}", path.display()),
    });
    let Some(llama_bin) = hw.llama_server_path else {
        anyhow::bail!(
            "No `llama-server` found (checked PATH, /opt/homebrew/bin, ~/.unsloth/llama.cpp/build/bin). \
             Install via `brew install llama.cpp` or build Unsloth's llama.cpp."
        );
    };

    crate::ensure_tls_provider();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(2))
        .build()?;
    let model_label = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string());
    if let Some(existing) = server_status()
        && existing.model == model_label
        && client
            .get(format!(
                "{}/models",
                existing.base_url.trim_end_matches('/')
            ))
            .send()
            .await
            .is_ok_and(|r| r.status().is_success())
    {
        on_progress(EngineProgress::Ready {
            state: existing.clone(),
        });
        return Ok(existing);
    }
    let _ = stop_server();

    let port = pick_available_port(DEFAULT_PORT)?;
    let dir = runtime_dir();
    std::fs::create_dir_all(&dir)?;
    let log_path = dir.join("server.log");
    let stdout_file = std::fs::File::create(&log_path)?;
    let stderr_file = stdout_file.try_clone()?;

    let child = Command::new(&llama_bin)
        .args([
            "-m",
            &path.display().to_string(),
            "--host",
            "127.0.0.1",
            "--port",
            &port.to_string(),
            "-c",
            "8192",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout_file))
        .stderr(Stdio::from(stderr_file))
        .spawn()?;

    let base_url = format!("http://127.0.0.1:{port}/v1");
    let state = LocalServerState {
        backend: "llama-server".to_string(),
        model: model_label,
        base_url: base_url.clone(),
        port,
        pid: child.id(),
        log_path: log_path.clone(),
    };
    save_server_state(&dir, &state)?;

    for _ in 0..180 {
        if client
            .get(format!("{base_url}/models"))
            .send()
            .await
            .is_ok_and(|r| r.status().is_success())
        {
            on_progress(EngineProgress::Ready {
                state: state.clone(),
            });
            return Ok(state);
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    anyhow::bail!(
        "Timed out waiting for llama-server at {base_url} (check log: {})",
        log_path.display()
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "kraut-local-engine-test-{label}-{}-{nanos}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&dir);
        dir
    }

    #[test]
    fn resolve_hf_model_preserves_full_repo_ids() {
        assert_eq!(
            resolve_hf_model("google/gemma-3-4b-it", "mac"),
            "google/gemma-3-4b-it"
        );
        assert_eq!(
            resolve_hf_model("mlx-community/Qwen3-8B-4bit", "cuda"),
            "mlx-community/Qwen3-8B-4bit"
        );
        assert_eq!(
            resolve_hf_model("  org/custom-model  ", "cpu"),
            "org/custom-model"
        );
    }

    #[test]
    fn resolve_hf_model_maps_aliases_for_mac_and_other() {
        let cases = [
            (
                "gemma",
                "mlx-community/gemma-3-4b-it-4bit",
                "google/gemma-3-4b-it",
            ),
            (
                "gemma3",
                "mlx-community/gemma-3-4b-it-4bit",
                "google/gemma-3-4b-it",
            ),
            (
                "gemma-3",
                "mlx-community/gemma-3-4b-it-4bit",
                "google/gemma-3-4b-it",
            ),
            (
                "gemma-12b",
                "mlx-community/gemma-3-12b-it-4bit",
                "google/gemma-3-12b-it",
            ),
            (
                "gemma3-12b",
                "mlx-community/gemma-3-12b-it-4bit",
                "google/gemma-3-12b-it",
            ),
            (
                "gemma-27b",
                "mlx-community/gemma-3-27b-it-4bit",
                "google/gemma-3-27b-it",
            ),
            (
                "gemma3-27b",
                "mlx-community/gemma-3-27b-it-4bit",
                "google/gemma-3-27b-it",
            ),
            ("qwen", "mlx-community/Qwen3-8B-4bit", "Qwen/Qwen3-8B"),
            ("qwen3", "mlx-community/Qwen3-8B-4bit", "Qwen/Qwen3-8B"),
            ("qwen3-8b", "mlx-community/Qwen3-8B-4bit", "Qwen/Qwen3-8B"),
            (
                "qwen3-coder",
                "mlx-community/Qwen3-Coder-30B-A3B-Instruct-4bit",
                "Qwen/Qwen3-Coder-30B-A3B-Instruct",
            ),
            (
                "llama",
                "mlx-community/Llama-3.2-3B-Instruct-4bit",
                "meta-llama/Llama-3.2-3B-Instruct",
            ),
            (
                "llama3.2",
                "mlx-community/Llama-3.2-3B-Instruct-4bit",
                "meta-llama/Llama-3.2-3B-Instruct",
            ),
            (
                "deepseek",
                "mlx-community/DeepSeek-R1-Distill-Qwen-7B-4bit",
                "deepseek-ai/DeepSeek-R1-Distill-Qwen-7B",
            ),
            (
                "deepseek-r1",
                "mlx-community/DeepSeek-R1-Distill-Qwen-7B-4bit",
                "deepseek-ai/DeepSeek-R1-Distill-Qwen-7B",
            ),
            (
                "mistral",
                "mlx-community/Mistral-7B-Instruct-v0.3-4bit",
                "mistralai/Mistral-7B-Instruct-v0.3",
            ),
        ];

        for (alias, mac_expected, other_expected) in cases {
            assert_eq!(resolve_hf_model(alias, "mac"), mac_expected);
            assert_eq!(
                resolve_hf_model(&alias.to_ascii_uppercase(), "mac"),
                mac_expected
            );
            assert_eq!(resolve_hf_model(alias, "cuda"), other_expected);
            assert_eq!(resolve_hf_model(alias, "rocm"), other_expected);
            assert_eq!(resolve_hf_model(alias, "cpu"), other_expected);
        }

        assert_eq!(resolve_hf_model("unknown-alias", "mac"), "unknown-alias");
        assert_eq!(resolve_hf_model("unknown-alias", "cpu"), "unknown-alias");
    }

    #[test]
    fn resolve_local_model_path_detects_gguf_and_hf_dir() {
        let dir = std::env::temp_dir().join(format!("kraut-local-model-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let gguf = dir.join("demo.gguf");
        std::fs::write(&gguf, b"GGUF").unwrap();
        assert_eq!(
            resolve_local_model_path(&gguf.display().to_string()),
            Some(gguf)
        );

        let hf_dir = dir.join("my-model");
        std::fs::create_dir_all(&hf_dir).unwrap();
        std::fs::write(hf_dir.join("config.json"), b"{}").unwrap();
        assert_eq!(
            resolve_local_model_path(&hf_dir.display().to_string()),
            Some(hf_dir)
        );

        assert!(resolve_local_model_path("ant:opus").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn detect_hardware_populates_basics() {
        let hw = detect_hardware();
        assert!(!hw.platform.is_empty());
        assert!(!hw.arch.is_empty());
        assert!(matches!(
            hw.gpu_branch.as_str(),
            "mac" | "cuda" | "rocm" | "cpu"
        ));
        if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            assert_eq!(hw.gpu_branch, "mac");
            assert_eq!(hw.arch, "arm64");
            assert!(hw.total_memory_gb.unwrap_or(0) > 0);
        }
    }

    #[test]
    fn format_diagnostics_contains_expected_sections() {
        let hw = HardwareInfo {
            platform: "macos".to_string(),
            arch: "arm64".to_string(),
            gpu_branch: "mac".to_string(),
            gpu_name: Some("Apple M3 Max".to_string()),
            total_memory_gb: Some(64),
            python_version: Some("3.12.8".to_string()),
            uv_path: Some(PathBuf::from("/opt/homebrew/bin/uv")),
            ollama_path: None,
            llama_server_path: None,
            mlx_server_path: Some(PathBuf::from("/tmp/venv/bin/mlx_lm.server")),
        };

        let formatted = format_diagnostics(&hw);
        assert!(formatted.contains("Kraut Local Engine Diagnostics"));
        assert!(formatted.contains("platform       macos"));
        assert!(formatted.contains("arch           arm64"));
        assert!(formatted.contains("gpu_branch     mac"));
        assert!(formatted.contains("Apple M3 Max"));
        assert!(formatted.contains("64 GB"));
        assert!(formatted.contains("3.12.8"));
        assert!(formatted.contains("/opt/homebrew/bin/uv"));
        assert!(formatted.contains("not found"));
        assert!(formatted.contains("/tmp/venv/bin/mlx_lm.server"));
        assert!(formatted.contains("[DIAG] platform=macos arch=arm64 gpu_branch=mac"));
    }

    #[test]
    fn server_status_handles_missing_invalid_and_dead_state() {
        let dir = unique_temp_dir("status");
        assert!(read_server_status_in(&dir).is_none());

        fs::write(server_state_path(&dir), "not-json").unwrap();
        assert!(read_server_status_in(&dir).is_none());

        let dead_state = LocalServerState {
            backend: "mlx-lm".to_string(),
            model: "mlx-community/gemma-3-4b-it-4bit".to_string(),
            base_url: "http://127.0.0.1:18432/v1".to_string(),
            port: 18432,
            pid: 0,
            log_path: server_log_path(&dir),
        };
        save_server_state(&dir, &dead_state).unwrap();
        assert!(read_server_status_in(&dir).is_none());

        let parsed = read_server_state_in(&dir).unwrap();
        assert_eq!(parsed, dead_state);

        let _ = fs::remove_dir_all(&dir);
        let _ = server_status();
    }

    #[test]
    fn pick_available_port_returns_nonzero_port() {
        let port = pick_available_port(0).unwrap();
        assert!(port > 0);
    }
}
