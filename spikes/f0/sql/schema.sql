-- F0 spike: a cut-down SAC schema (organizations, gates, lanes, people, vehicles, visits, edge
-- events) with SAC's benchmark size: 25k visits. `sim reset` runs this as the project role.
drop table if exists edge_events, visits, vehicles, persons, lanes, gates, organizations cascade;

create table organizations (id int primary key, name text not null);
create table gates (id int primary key, organization_id int not null references organizations, name text not null);
create table lanes (
    id int primary key,
    gate_id int not null references gates,
    name text not null,
    direction text not null check (direction in ('in', 'out')),
    device text not null
);
create table persons (
    id serial primary key,
    organization_id int not null references organizations,
    name text not null,
    phone text,
    kind text not null
);
create table vehicles (
    id serial primary key,
    organization_id int not null references organizations,
    plate text not null,
    plate_loose text not null,
    person_id int references persons,
    allowed boolean not null default true
);
create index vehicles_plate on vehicles (organization_id, plate_loose);
create index vehicles_trgm on vehicles using gin (plate_loose gin_trgm_ops);
create table visits (
    id bigserial primary key,
    organization_id int not null references organizations,
    vehicle_id int references vehicles,
    person_id int references persons,
    plate text,
    lane_in int references lanes,
    lane_out int references lanes,
    entry_at timestamptz,
    exit_at timestamptz,
    seen_at timestamptz not null default now(),
    status text not null
);
create index visits_page on visits (organization_id, id desc);
create index visits_open on visits (vehicle_id) where exit_at is null;
create table edge_events (
    id bigserial primary key,
    event_id text not null unique,
    lane_id int not null references lanes,
    plate text,
    conf real,
    action text not null,
    visit_id bigint,
    at timestamptz not null default now()
);

insert into organizations values (1, 'DHA Phase 6');
insert into gates select g, 1, 'Gate ' || g from generate_series(1, 4) g;
insert into lanes
select l, (l + 1) / 2, 'Lane ' || l, case when l % 2 = 1 then 'in' else 'out' end, 'dev-' || ((l + 1) / 2)
from generate_series(1, 8) l;

insert into persons (organization_id, name, phone, kind)
select 1, 'Person ' || i, '+92300' || lpad((i * 7919 % 10000000)::text, 7, '0'),
       (array['resident', 'employee', 'visitor'])[1 + i % 3]
from generate_series(1, 5000) i;

-- Plates like LEB-4821; plate_loose is the plate without punctuation.
insert into vehicles (organization_id, plate, plate_loose, person_id, allowed)
select 1, p, replace(p, '-', ''), 1 + i % 5000, i % 17 <> 0
from (
    select i, chr(65 + i % 26) || chr(65 + (i / 26) % 26) || chr(65 + (i / 676) % 26) || '-'
           || lpad((i * 7919 % 10000)::text, 4, '0') as p
    from generate_series(1, 8000) i
) s;

insert into visits (organization_id, vehicle_id, person_id, plate, lane_in, lane_out, entry_at, exit_at, seen_at, status)
select 1, v.id, v.person_id, v.plate, 1 + 2 * (i % 4), 2 + 2 * (i % 4),
       now() - make_interval(mins => i * 3),
       case when i % 10 = 0 then null else now() - make_interval(mins => i * 3 - 40) end,
       now() - make_interval(mins => i * 3 - 40),
       case when i % 10 = 0 then 'inside' else 'done' end
from generate_series(1, 25000) i
join vehicles v on v.id = 1 + (i * 31) % 8000;

analyze;
