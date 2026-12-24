-- The gate: lanes on devices, vehicles, visits, and the events that made them.
create table lanes (
    id int primary key,
    organization text not null,
    name text not null,
    direction text not null check (direction in ('in', 'out')),
    device text not null
);

create table vehicles (
    id int primary key generated always as identity,
    organization text not null,
    plate_loose text not null,
    allowed boolean not null default true,
    owner_email text,
    unique (organization, plate_loose)
);

create table visits (
    id int primary key generated always as identity,
    organization text not null,
    lane_id int not null references lanes,
    vehicle_id int references vehicles,
    plate text not null,
    status text not null,
    entry_at timestamptz,
    exit_at timestamptz
);
create index visits_page on visits (organization, id desc);
create index visits_open on visits (vehicle_id) where exit_at is null;

-- Delivery is at least once, and devices resend. An event has its visit once, and is done when
-- the barrier, the dashboards and the receipt have it too.
create table edge_events (
    event_id text primary key,
    visit_id int references visits,
    done_at timestamptz,
    at timestamptz not null default now()
);
