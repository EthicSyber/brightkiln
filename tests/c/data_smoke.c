/* Data C API smoke test: parse, navigate, build, write, a streaming reader and writer, documents per CSV row, and
 * a component to and from data, all through the public header. */
#include "brightkiln.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CHECK(x)                                                                     \
    do {                                                                             \
        int32_t r_ = (x);                                                            \
        if (r_ < 0) {                                                                \
            char m_[256];                                                            \
            size_t n_ = bk_last_error_message((uint8_t *)m_, sizeof m_ - 1);        \
            m_[n_ < sizeof m_ ? n_ : sizeof m_ - 1] = 0;                             \
            fprintf(stderr, "%s:%d: %s -> %d (%s)\n", __FILE__, __LINE__, #x, r_, m_); \
            exit(1);                                                                 \
        }                                                                            \
    } while (0)
#define EXPECT(c)                                                     \
    do {                                                              \
        if (!(c)) {                                                   \
            fprintf(stderr, "%s:%d: expected %s\n", __FILE__, __LINE__, #c); \
            exit(1);                                                  \
        }                                                             \
    } while (0)

static BkDataValue value(uint32_t kind) {
    BkDataValue v;
    memset(&v, 0, sizeof v);
    v.kind = kind;
    return v;
}

static BkDataEvent event(uint32_t kind, const char *text) {
    BkDataEvent e;
    memset(&e, 0, sizeof e);
    e.kind = kind;
    e.text = text;
    e.text_len = text ? strlen(text) : 0;
    return e;
}

int main(void) {
    /* Parse and navigate. */
    const char *json = "{\"name\": \"Ship\", \"hp\": 100, \"pos\": [1.5, -2]}";
    BkDataDoc *doc = NULL;
    CHECK(bk_data_parse(BK_DATA_JSON, (const uint8_t *)json, strlen(json), NULL, &doc));
    uint32_t root = 0, hp = 0, pos = 0, item = 0;
    CHECK(bk_data_root(doc, &root));
    EXPECT(bk_data_object_find(doc, root, "hp", 2, &hp) == 1);
    BkDataValue v;
    CHECK(bk_data_node_get(doc, hp, &v));
    EXPECT(v.kind == BK_DATA_K_INT && v.i == 100);
    EXPECT(bk_data_object_find(doc, root, "pos", 3, &pos) == 1);
    CHECK(bk_data_node_child(doc, pos, 0, &item));
    CHECK(bk_data_node_get(doc, item, &v));
    EXPECT(v.kind == BK_DATA_K_FLOAT && v.f == 1.5);
    uint32_t name = 0;
    EXPECT(bk_data_object_find(doc, root, "name", 4, &name) == 1);
    char buf[256];
    size_t len = 0;
    CHECK(bk_data_node_text(doc, name, (uint8_t *)buf, sizeof buf, &len));
    EXPECT(len == 4 && memcmp(buf, "Ship", 4) == 0);

    /* Build and write. */
    BkDataValue s = value(BK_DATA_K_STRING);
    s.text = "fast";
    s.text_len = 4;
    uint32_t added = 0;
    CHECK(bk_data_add(doc, root, "tag", 3, &s, &added));
    CHECK(bk_data_write(doc, root, BK_DATA_JSON, NULL, (uint8_t *)buf, sizeof buf, &len));
    EXPECT(len == strlen("{\"name\":\"Ship\",\"hp\":100,\"pos\":[1.5,-2],\"tag\":\"fast\"}"));
    EXPECT(memcmp(buf, "{\"name\":\"Ship\",\"hp\":100,\"pos\":[1.5,-2],\"tag\":\"fast\"}", len) == 0);
    BkDataOptions opts;
    CHECK(bk_data_options_default(&opts));
    CHECK(bk_data_write(doc, root, BK_DATA_BINARY, &opts, (uint8_t *)buf, sizeof buf, &len));
    EXPECT(len > 5 && memcmp(buf, "BKDT", 4) == 0);

    /* An error with its position. */
    BkDataDoc *bad = NULL;
    EXPECT(bk_data_parse(BK_DATA_JSON, (const uint8_t *)"[1,\n x]", 7, NULL, &bad) == BK_ERR_DECODE);
    uint32_t line = 0, column = 0;
    EXPECT(bk_data_error_position(&line, &column, NULL) == 1 && line == 2 && column == 2);

    /* A streaming reader fed one byte at a time. */
    BkDataReader *reader = NULL;
    CHECK(bk_data_reader_new(BK_DATA_XML, NULL, &reader));
    const char *xml = "<a b=\"1\">hi</a>";
    size_t fed = 0;
    int starts = 0, attrs = 0;
    for (;;) {
        BkDataEvent e;
        int32_t step = bk_data_reader_next(reader, &e);
        CHECK(step);
        if (step == BK_DATA_END) break;
        if (step == BK_DATA_NEED_MORE) {
            if (fed < strlen(xml)) {
                CHECK(bk_data_reader_feed(reader, (const uint8_t *)xml + fed, 1));
                fed++;
            } else {
                CHECK(bk_data_reader_finish(reader));
            }
            continue;
        }
        if (e.kind == BK_DATA_EV_START_ELEMENT) {
            starts++;
            attrs += (int)e.attr_count;
            CHECK(bk_data_reader_attr_value(reader, 0, (uint8_t *)buf, sizeof buf, &len));
            EXPECT(len == 1 && buf[0] == '1');
        }
    }
    EXPECT(starts == 1 && attrs == 1);
    CHECK(bk_data_reader_free(reader));

    /* One document per CSV row. */
    opts.csv.header = 1;
    opts.csv.infer = 1;
    CHECK(bk_data_reader_new(BK_DATA_CSV, &opts, &reader));
    const char *csv = "name,hp\nann,30\nbob,45\n";
    CHECK(bk_data_reader_feed(reader, (const uint8_t *)csv, strlen(csv)));
    CHECK(bk_data_reader_finish(reader));
    int64_t total = 0;
    int rows = 0;
    BkDataDoc *row = NULL;
    while (bk_data_reader_next_document(reader, &row) == BK_DATA_EVENT) {
        uint32_t r = 0, h = 0;
        CHECK(bk_data_root(row, &r));
        EXPECT(bk_data_object_find(row, r, "hp", 2, &h) == 1);
        CHECK(bk_data_node_get(row, h, &v));
        total += v.i;
        rows++;
        CHECK(bk_data_doc_free(row));
    }
    EXPECT(rows == 2 && total == 75);
    CHECK(bk_data_reader_free(reader));

    /* A streaming writer to memory. */
    BkDataWriter *writer = NULL;
    CHECK(bk_data_writer_new(BK_DATA_JSON, NULL, &writer));
    BkDataEvent evs[4] = {event(BK_DATA_EV_START_ARRAY, NULL), event(BK_DATA_EV_INT, NULL),
                          event(BK_DATA_EV_STRING, "x"), event(BK_DATA_EV_END_ARRAY, NULL)};
    evs[1].i = 7;
    for (int i = 0; i < 4; i++) CHECK(bk_data_writer_write(writer, &evs[i]));
    CHECK(bk_data_writer_finish(writer));
    CHECK(bk_data_writer_take(writer, (uint8_t *)buf, sizeof buf, &len));
    EXPECT(len == 7 && memcmp(buf, "[7,\"x\"]", 7) == 0);
    CHECK(bk_data_writer_free(writer));

    /* A component to data and back. */
    BkEcsWorld *world = NULL;
    CHECK(bk_ecs_world_new(&world));
    BkEcsFieldDef field = {"hp", 2, BK_ECS_FIELD_I32, NULL, 0};
    uint32_t stats = 0;
    CHECK(bk_ecs_register(world, "Stats", 5, &field, 1, &stats));
    uint64_t e1 = 0, e2 = 0;
    CHECK(bk_ecs_spawn(world, &e1));
    CHECK(bk_ecs_spawn(world, &e2));
    CHECK(bk_ecs_add_id(world, e1, stats));
    BkEcsValue ev;
    memset(&ev, 0, sizeof ev);
    ev.kind = BK_ECS_FIELD_I32;
    ev.i = 42;
    CHECK(bk_ecs_set_field(world, e1, stats, 0, &ev));
    BkDataDoc *comp = NULL;
    CHECK(bk_data_doc_new(&comp));
    uint32_t cnode = 0;
    CHECK(bk_ecs_component_to_data(world, e1, stats, NULL, comp, 0, NULL, 0, &cnode));
    CHECK(bk_ecs_component_from_data(world, e2, stats, comp, cnode, NULL, NULL));
    CHECK(bk_ecs_get_field(world, e2, stats, 0, &ev));
    EXPECT(ev.i == 42);
    CHECK(bk_data_doc_free(comp));

    /* Prefabs and the world as data, in every world format. */
    CHECK(bk_ecs_prefab_define(world, "Blob", 4, e1));
    uint64_t inst = 0;
    CHECK(bk_ecs_prefab_instantiate(world, "Blob", 4, 0, &inst));
    size_t pcount = 0;
    CHECK(bk_ecs_prefab_count(world, &pcount));
    EXPECT(pcount == 1);
    EXPECT(bk_ecs_prefab_of(world, inst, (uint8_t *)buf, sizeof buf, &len) == 1 && len == 4);
    char wbuf[2048];
    const uint32_t formats[3] = {BK_DATA_JSON, BK_DATA_XML, BK_DATA_BINARY};
    for (int f = 0; f < 3; f++) {
        CHECK(bk_ecs_world_write_data(world, formats[f], 0, NULL, (uint8_t *)wbuf, sizeof wbuf, &len));
        EXPECT(len <= sizeof wbuf);
        BkEcsWorld *w2 = NULL;
        CHECK(bk_ecs_world_new(&w2));
        uint32_t stats2 = 0;
        CHECK(bk_ecs_register(w2, "Stats", 5, &field, 1, &stats2));
        uint64_t roots[8];
        size_t nroots = 0;
        CHECK(bk_ecs_world_read_data(w2, formats[f], (const uint8_t *)wbuf, len, NULL, NULL, roots, 8, &nroots));
        EXPECT(nroots == 3);
        EXPECT(bk_ecs_prefab_of(w2, roots[2], NULL, 0, &len) == 1 && len == 4);
        BkDataDoc *wd = NULL;
        uint32_t wnode = 0;
        CHECK(bk_data_doc_new(&wd));
        CHECK(bk_ecs_world_to_data(w2, formats[f], 1, wd, 0, NULL, 0, &wnode));
        CHECK(bk_data_doc_free(wd));
        CHECK(bk_ecs_world_free(w2));
    }
    const char *typo = "{\"format\": \"brightkiln-world\", \"version\": 1, \"entites\": []}";
    uint64_t r0[1];
    size_t n0 = 0;
    EXPECT(bk_ecs_world_read_data(world, BK_DATA_JSON, (const uint8_t *)typo, strlen(typo), NULL, NULL, r0, 1, &n0) ==
           BK_ERR_DECODE);
    uint32_t eline = 0, ecol = 0;
    uint64_t eoff = 0;
    EXPECT(bk_data_error_position(&eline, &ecol, &eoff) == 1 && eline == 1 && ecol == 57);
    EXPECT(bk_ecs_prefab_remove(world, "Blob", 4) == 1);
    CHECK(bk_ecs_world_free(world));

    CHECK(bk_data_doc_free(doc));
    EXPECT(bk_data_doc_live_handles() == 0);
    printf("data C ABI ok\n");
    return 0;
}
