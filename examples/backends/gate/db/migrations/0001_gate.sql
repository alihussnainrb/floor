-- The gate: lanes on devices, vehicles, visits and the events that made them.
create table lanes (
    id bigint primary key,
    organization text not null,
    name text not null,
    direction text not null check (direction in ('in', 'out')),
    device text not null
);

create table vehicles (
    id bigserial primary key,
    organization text not null,
    plate text not null,
    plate_loose text not null,
    allowed boolean not null default true,
    unique (organization, plate_loose)
);

create table visits (
    id bigserial primary key,
    organization text not null,
    lane_id bigint not null references lanes,
    vehicle_id bigint references vehicles,
    plate text not null,
    status text not null,
    entry_at timestamptz,
    exit_at timestamptz,
    seen_at timestamptz not null default now()
);
create index visits_page on visits (organization, id desc);
create index visits_open on visits (vehicle_id) where exit_at is null;

create table edge_events (
    event_id text primary key,
    lane_id bigint not null references lanes,
    action text not null,
    visit_id bigint references visits,
    at timestamptz not null default now()
);

-- One organization's gate: lane 1 in and lane 2 out, both on device dev-1.
insert into lanes values (1, 'test-org', 'Main gate in', 'in', 'dev-1'), (2, 'test-org', 'Main gate out', 'out', 'dev-1');
