create table notes (
    id bigserial primary key,
    organization text not null,
    text text not null,
    created_at timestamptz not null default now()
);
