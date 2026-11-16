//! The wasm alternative: the same backend as a component, an instance per request or trigger,
//! inside this process, with SQL through a pool the host owns (as floord's runtime would).

use std::sync::Arc;

use anyhow::anyhow;
use serde_json::{Map, Value};
use sqlx::postgres::PgRow;
use sqlx::{Column, PgPool, Postgres, Row, Transaction, TypeInfo};
use wasmtime::component::{Component, HasSelf, Linker, ResourceTable};
use wasmtime::{Config, Engine, InstanceAllocationStrategy, PoolingAllocationConfig, Store};
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

use crate::Recorder;

wasmtime::component::bindgen!({
    world: "backend",
    path: "../wit",
    imports: { default: async },
    exports: { default: async },
});

use exports::f0::spike::handler::Request as WasmRequest;

fn wt(e: wasmtime::Error) -> anyhow::Error {
    anyhow!("{e:#}")
}

pub fn engine(pooling: bool) -> anyhow::Result<Engine> {
    let mut cfg = Config::new();
    cfg.wasm_component_model(true);
    if pooling {
        let mut p = PoolingAllocationConfig::default();
        p.total_component_instances(64).total_memories(64).total_tables(64).max_memory_size(64 << 20);
        cfg.allocation_strategy(InstanceAllocationStrategy::Pooling(p));
    }
    Engine::new(&cfg).map_err(wt)
}

pub struct Ctx {
    wasi: WasiCtx,
    table: ResourceTable,
    pool: PgPool,
    tx: Option<Transaction<'static, Postgres>>,
    rec: Arc<Recorder>,
}

impl WasiView for Ctx {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView { ctx: &mut self.wasi, table: &mut self.table }
    }
}

fn s(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn row_json(row: &PgRow) -> Value {
    let mut m = Map::new();
    for (i, col) in row.columns().iter().enumerate() {
        let v = match col.type_info().name() {
            "INT2" => row.try_get::<Option<i16>, _>(i).ok().flatten().map(Value::from),
            "INT4" => row.try_get::<Option<i32>, _>(i).ok().flatten().map(Value::from),
            "INT8" => row.try_get::<Option<i64>, _>(i).ok().flatten().map(Value::from),
            "FLOAT4" => row.try_get::<Option<f32>, _>(i).ok().flatten().map(|f| Value::from(f as f64)),
            "FLOAT8" => row.try_get::<Option<f64>, _>(i).ok().flatten().map(Value::from),
            "BOOL" => row.try_get::<Option<bool>, _>(i).ok().flatten().map(Value::from),
            "JSON" | "JSONB" => row.try_get::<Option<Value>, _>(i).ok().flatten(),
            "VOID" => None,
            _ => row.try_get::<Option<String>, _>(i).ok().flatten().map(Value::from),
        };
        m.insert(col.name().to_owned(), v.unwrap_or(Value::Null));
    }
    Value::Object(m)
}

impl f0::spike::sql::Host for Ctx {
    async fn query(&mut self, sql: String, params: String) -> Result<String, String> {
        let params: Vec<Value> = serde_json::from_str(&params).map_err(s)?;
        let mut q = sqlx::query(sqlx::AssertSqlSafe(sql));
        for p in params {
            q = match p {
                // Prepared statements are cached per connection with their parameter types, so
                // a null must have the same type as the values it stands in for. Every nullable
                // parameter in these queries is an int8; a real `sql` interface needs typed
                // parameters (a finding of the spike).
                Value::Null => q.bind(None::<i64>),
                Value::Bool(b) => q.bind(b),
                Value::Number(n) if n.is_i64() => q.bind(n.as_i64()),
                Value::Number(n) => q.bind(n.as_f64()),
                Value::String(v) => q.bind(v),
                other => q.bind(other),
            };
        }
        let rows = match self.tx.as_mut() {
            Some(tx) => q.fetch_all(&mut **tx).await,
            None => q.fetch_all(&self.pool).await,
        }
        .map_err(s)?;
        Ok(Value::Array(rows.iter().map(row_json).collect()).to_string())
    }

    async fn begin(&mut self) -> Result<(), String> {
        self.tx = Some(self.pool.begin().await.map_err(s)?);
        Ok(())
    }

    async fn commit(&mut self) -> Result<(), String> {
        match self.tx.take() {
            Some(tx) => tx.commit().await.map_err(s),
            None => Err("no transaction".into()),
        }
    }

    async fn rollback(&mut self) -> Result<(), String> {
        match self.tx.take() {
            Some(tx) => tx.rollback().await.map_err(s),
            None => Ok(()),
        }
    }
}

impl f0::spike::floor::Host for Ctx {
    async fn call(&mut self, svc: String, method: String, args: String) -> Result<String, String> {
        let args: Value = serde_json::from_str(&args).map_err(s)?;
        self.rec.call(&svc, &method, &args).map(|v| v.to_string())
    }
}

pub struct Wasm {
    engine: Engine,
    pre: BackendPre<Ctx>,
    pool: PgPool,
    rec: Arc<Recorder>,
}

impl Wasm {
    /// Compiles the component and links it, ready to instantiate.
    /// A `.cwasm` file is a component precompiled by `f0-sim precompile` (as floord would at
    /// deploy), so loading it doesn't run Cranelift.
    pub fn load(engine: &Engine, path: &str, pool: PgPool, rec: Arc<Recorder>) -> anyhow::Result<Self> {
        let component = if path.ends_with(".cwasm") {
            // Safety: the file was written by `precompile` with the same engine settings.
            unsafe { Component::deserialize_file(engine, path) }.map_err(wt)?
        } else {
            Component::from_file(engine, path).map_err(wt)?
        };
        let mut linker = Linker::new(engine);
        wasmtime_wasi::p2::add_to_linker_async(&mut linker).map_err(wt)?;
        Backend::add_to_linker::<Ctx, HasSelf<Ctx>>(&mut linker, |c| c).map_err(wt)?;
        let pre = BackendPre::new(linker.instantiate_pre(&component).map_err(wt)?).map_err(wt)?;
        Ok(Self { engine: engine.clone(), pre, pool, rec })
    }

    fn store(&self) -> Store<Ctx> {
        Store::new(
            &self.engine,
            Ctx { wasi: WasiCtx::builder().build(), table: ResourceTable::new(), pool: self.pool.clone(), tx: None, rec: self.rec.clone() },
        )
    }

    pub async fn http(&self, method: &str, path: &str, query: &str, org: i64) -> anyhow::Result<(u16, String)> {
        let mut store = self.store();
        let b = self.pre.instantiate_async(&mut store).await.map_err(wt)?;
        let req = WasmRequest { method: method.into(), path: path.into(), query: query.into(), org };
        let r = b.f0_spike_handler().call_http(&mut store, &req).await.map_err(wt)?;
        Ok((r.status, r.body))
    }

    pub async fn trigger(&self, topic: &str, body: &str) -> Result<(), String> {
        let mut store = self.store();
        let b = self.pre.instantiate_async(&mut store).await.map_err(|e| format!("{e:#}"))?;
        b.f0_spike_handler().call_trigger(&mut store, topic, body).await.map_err(|e| format!("{e:#}"))?
    }
}
