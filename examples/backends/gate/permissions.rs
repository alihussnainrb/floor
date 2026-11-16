floor::permissions! {
    visits: { read: [admin, guard] },
    gates: { open: [admin, guard] },
    vehicles: { write: [admin] },
}
