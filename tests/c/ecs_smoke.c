/* ECS C API smoke test: components, a C system with commands and events, the hierarchy, transforms and world
 * text, all through the public header. */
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

typedef struct {
    uint32_t health;
    int runs;
} Game;

static BkEcsValue i32_value(int32_t i) {
    BkEcsValue v;
    memset(&v, 0, sizeof v);
    v.kind = BK_ECS_FIELD_I32;
    v.i = i;
    return v;
}

/* Every step: take 1 hp from each entity with Health; destroy (through commands) those at 0. */
static void damage(void *user, BkEcsWorld *w, BkEcsSystemCtx *ctx) {
    Game *g = user;
    uint32_t with[1] = {g->health};
    BkEcsQuery q;
    memset(&q, 0, sizeof q);
    q.with = with;
    q.with_count = 1;
    uint64_t ents[16];
    size_t n = 0;
    CHECK(bk_ecs_query(w, &q, ents, 16, &n));
    BkEcsCommands *cmds = NULL;
    CHECK(bk_ecs_ctx_commands(ctx, &cmds));
    for (size_t i = 0; i < n && i < 16; i++) {
        BkEcsValue v;
        CHECK(bk_ecs_get_field(w, ents[i], g->health, 0, &v));
        BkEcsValue nv = i32_value(v.i - 1);
        CHECK(bk_ecs_set_field(w, ents[i], g->health, 0, &nv));
        if (nv.i <= 0) CHECK(bk_ecs_cmd_destroy(cmds, ents[i]));
    }
    g->runs++;
}

int main(void) {
    BkEcsWorld *w = NULL;
    CHECK(bk_ecs_world_new(&w));
    BkEcsFieldDef hp = {"hp", 2, BK_ECS_FIELD_I32, NULL, 0};
    Game g = {0, 0};
    CHECK(bk_ecs_register(w, "Health", 6, &hp, 1, &g.health));

    uint64_t a = 0, b = 0;
    CHECK(bk_ecs_spawn(w, &a));
    CHECK(bk_ecs_spawn(w, &b));
    BkEcsValue two = i32_value(2), five = i32_value(5);
    EXPECT(bk_ecs_add_id(w, a, g.health) == 1);
    CHECK(bk_ecs_set_field(w, a, g.health, 0, &two));
    EXPECT(bk_ecs_add_id(w, b, g.health) == 1);
    CHECK(bk_ecs_set_field(w, b, g.health, 0, &five));

    BkEcsTransform t = {{100, 50}, 90, {1, 1}};
    CHECK(bk_ecs_set_transform(w, a, &t));
    BkEcsTransform tb = {{10, 0}, 0, {1, 1}};
    CHECK(bk_ecs_set_transform(w, b, &tb));
    CHECK(bk_ecs_set_parent(w, b, a, SIZE_MAX));
    CHECK(bk_ecs_propagate_transforms(w));
    BkEcsTransform gb;
    EXPECT(bk_ecs_get_global_transform(w, b, &gb) == 1);
    EXPECT(gb.pos.x > 99.99f && gb.pos.x < 100.01f && gb.pos.y > 59.99f && gb.pos.y < 60.01f);

    BkEcsSchedule *s = NULL;
    CHECK(bk_ecs_schedule_new(&s));
    BkEcsSystem sys = {&g, damage, NULL};
    CHECK(bk_ecs_schedule_add(s, "damage", 6, &sys));

    BkEcsEventCursor cur = {0};
    uint64_t seqs[8];
    size_t n = 0;
    CHECK(bk_ecs_read_events(w, BK_ECS_EV_DESTROYED, &cur, seqs, 8, &n));
    EXPECT(n == 0);
    CHECK(bk_ecs_schedule_run(s, w, 1.0f / 60));
    CHECK(bk_ecs_schedule_run(s, w, 1.0f / 60));
    EXPECT(g.runs == 2);
    EXPECT(bk_ecs_alive(w, a) == 0 && bk_ecs_alive(w, b) == 0); /* a reached 0; b went with it */
    CHECK(bk_ecs_read_events(w, BK_ECS_EV_DESTROYED, &cur, seqs, 8, &n));
    EXPECT(n == 2);
    BkEcsValue who;
    CHECK(bk_ecs_event_value(w, BK_ECS_EV_DESTROYED, seqs[0], 0, &who));
    EXPECT(who.kind == BK_ECS_FIELD_ENTITY && who.entity == b); /* children first */

    uint64_t c = 0;
    CHECK(bk_ecs_spawn(w, &c));
    EXPECT(bk_ecs_add_id(w, c, BK_ECS_C_NAME) == 1);
    BkEcsValue name;
    memset(&name, 0, sizeof name);
    name.kind = BK_ECS_FIELD_TEXT;
    name.text = "hero";
    name.text_len = 4;
    CHECK(bk_ecs_set_field(w, c, BK_ECS_C_NAME, 0, &name));
    char text[512];
    size_t len = 0;
    CHECK(bk_ecs_world_to_text(w, (uint8_t *)text, sizeof text - 1, &len));
    EXPECT(len < sizeof text);
    text[len] = 0;
    EXPECT(strstr(text, "\"hero\"") != NULL);

    BkEcsWorld *w2 = NULL;
    CHECK(bk_ecs_world_new(&w2));
    uint64_t roots[4];
    uint32_t line = 0;
    CHECK(bk_ecs_world_load_text(w2, text, len, roots, 4, &n, &line));
    EXPECT(n == 1);
    size_t nlen = 0;
    char back[16];
    CHECK(bk_ecs_get_text(w2, roots[0], BK_ECS_C_NAME, 0, (uint8_t *)back, sizeof back, &nlen));
    EXPECT(nlen == 4 && memcmp(back, "hero", 4) == 0);

    CHECK(bk_ecs_schedule_free(s));
    CHECK(bk_ecs_world_free(w2));
    CHECK(bk_ecs_world_free(w));
    EXPECT(bk_ecs_world_live_handles() == 0);
    printf("ECS C ABI ok\n");
    return 0;
}
