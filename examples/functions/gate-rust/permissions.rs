floor::permissions! {
    visits: { read: [admin, guard] },
    gates: { open: [admin, guard] },
    lanes: { watch: [admin, guard] },
}
