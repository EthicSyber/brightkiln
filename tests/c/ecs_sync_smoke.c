/* ECS built-ins, sync systems, sprite drawing and editor views smoke test, through the public header. */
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

static BkVec2 v2(float x, float y) {
    BkVec2 v = {x, y};
    return v;
}

static void place(BkEcsWorld *w, uint64_t e, float x, float y) {
    BkEcsTransform t = {v2(x, y), 0.0f, v2(1.0f, 1.0f)};
    CHECK(bk_ecs_set_transform(w, e, &t));
}

static void add(BkEcsSchedule *s, const char *name, BkEcsSystem sys) {
    CHECK(bk_ecs_schedule_add(s, name, strlen(name), &sys));
}

static void set_text(BkEcsWorld *w, uint64_t e, uint32_t comp, const char *t) {
    BkEcsValue v;
    memset(&v, 0, sizeof v);
    v.kind = BK_ECS_FIELD_TEXT;
    v.text = t;
    v.text_len = strlen(t);
    CHECK(bk_ecs_set_field(w, e, comp, 0, &v));
}

int main(void) {
    BkEcsWorld *w = NULL;
    CHECK(bk_ecs_world_new(&w));

    /* A player that falls under gravity, animates and is followed by the camera; a spinning torch with smoke. */
    uint64_t player = 0, torch = 0;
    CHECK(bk_ecs_spawn(w, &player));
    CHECK(bk_ecs_spawn(w, &torch));
    CHECK(bk_ecs_set_name(w, player, "player", 6));
    place(w, player, 40.0f, 20.0f);
    place(w, torch, 80.0f, 60.0f);
    BkEcsCollider col;
    CHECK(bk_ecs_collider_rect(&col, BK_BODY_DYNAMIC, 8.0f, 8.0f));
    CHECK(bk_ecs_set_collider(w, player, &col));
    BkEcsSprite sprite;
    CHECK(bk_ecs_sprite_init(&sprite, 1));
    sprite.pivot = v2(4.0f, 4.0f);
    CHECK(bk_ecs_set_sprite(w, player, &sprite));
    CHECK(bk_ecs_add_id(w, player, BK_ECS_C_SPRITE_ANIM));
    set_text(w, player, BK_ECS_C_SPRITE_ANIM, "walk");
    BkEcsCameraFollow follow;
    CHECK(bk_ecs_camera_follow_init(&follow));
    CHECK(bk_ecs_set_camera_follow(w, player, &follow));
    CHECK(bk_ecs_add_id(w, torch, BK_ECS_C_EMITTER));
    set_text(w, torch, BK_ECS_C_EMITTER, "smoke");
    BkEcsVelocity spin = {v2(0.0f, 0.0f), 90.0f};
    CHECK(bk_ecs_set_velocity(w, torch, &spin));

    BkPhysicsWorld *phys = NULL;
    CHECK(bk_physics_world_new(64.0f, &phys));
    CHECK(bk_physics_world_set_gravity(phys, v2(0.0f, 300.0f)));
    BkParticleSet *set = NULL;
    CHECK(bk_particle_set_new(1, &set));
    BkRect view = {0, 0, 160, 120};
    BkCamera *cam = NULL;
    CHECK(bk_camera_new(view, &cam));

    BkEcsPhysicsSync *ps = NULL;
    CHECK(bk_ecs_physics_sync_new(phys, &ps));
    BkEcsAnimSync *as = NULL;
    CHECK(bk_ecs_anim_sync_new(&as));
    uint32_t frames[2] = {0, 1};
    double times[2] = {0.1, 0.1};
    BkAnimation *walk = NULL;
    bk_animation_new(frames, times, 2, BK_ANIM_LOOP, &walk);
    EXPECT(walk != NULL);
    CHECK(bk_ecs_anim_sync_add_clip(as, "walk", 4, walk));
    bk_animation_free(walk);
    BkEcsEmitterSync *es = NULL;
    CHECK(bk_ecs_emitter_sync_new(set, &es));
    BkEmitterConfig smoke;
    CHECK(bk_emitter_config_init(&smoke));
    CHECK(bk_ecs_emitter_sync_add_preset(es, "smoke", 5, &smoke));
    BkEcsCameraSync *cs = NULL;
    CHECK(bk_ecs_camera_sync_new(cam, &cs));

    /* The suggested order: velocity, physics, transforms, animation, emitters, camera. */
    BkEcsSchedule *s = NULL;
    CHECK(bk_ecs_schedule_new(&s));
    BkEcsSystem sys;
    CHECK(bk_ecs_velocity_system(&sys));
    add(s, "velocity", sys);
    CHECK(bk_ecs_physics_sync_system(ps, &sys));
    add(s, "physics", sys);
    CHECK(bk_ecs_propagate_system(&sys));
    add(s, "transforms", sys);
    CHECK(bk_ecs_anim_sync_system(as, &sys));
    add(s, "animation", sys);
    CHECK(bk_ecs_emitter_sync_system(es, &sys));
    add(s, "emitters", sys);
    CHECK(bk_ecs_camera_sync_system(cs, &sys));
    add(s, "camera", sys);
    for (int i = 0; i < 21; i++) {
        CHECK(bk_ecs_schedule_run(s, w, 1.0f / 60.0f));
    }

    BkEcsTransform t;
    EXPECT(bk_ecs_get_transform(w, player, &t) == 1 && t.pos.y > 20.0f);
    EXPECT(bk_ecs_get_transform(w, torch, &t) == 1 && t.angle > 20.0f);
    CHECK(bk_ecs_get_sprite(w, player, &sprite));
    EXPECT(sprite.frame == 1);
    uint32_t body = 0;
    uint64_t owner = 0;
    EXPECT(bk_ecs_get_body(w, player, &body) == 1);
    EXPECT(bk_ecs_physics_sync_entity_of(ps, body, &owner) == 1 && owner == player);
    uint64_t target = 0;
    EXPECT(bk_ecs_camera_target(w, &target) == 1 && target == player);

    /* Sprite drawing: a 2-frame sheet for image key 1, compared with blitting by hand. */
    uint8_t px[16 * 8 * 4];
    for (size_t i = 0; i < sizeof px; i++) {
        px[i] = (uint8_t)(i * 37u + 128u);
    }
    BkSurface *sheet_img = NULL;
    bk_surface_from_rgba(16, 8, px, sizeof px, &sheet_img);
    EXPECT(sheet_img != NULL);
    BkSpriteSheet sheet;
    CHECK(bk_sprite_sheet_init(&sheet, 16, 8, 8, 8, 0, 0));
    BkEcsSpriteDraw draws[4];
    size_t n = 0;
    CHECK(bk_ecs_sprite_draws(w, draws, 4, &n));
    EXPECT(n == 1 && draws[0].entity == player && draws[0].frame == 1);
    BkEcsSpriteImage images[1] = {{1, sheet_img, &sheet}};
    BkSurface *screen = NULL;
    bk_surface_new(160, 120, &screen);
    CHECK(bk_ecs_draw_sprites(screen, draws, n, cam, images, 1));
    BkSurface *by_hand = NULL;
    bk_surface_new(160, 120, &by_hand);
    float x = 0.0f, y = 0.0f;
    BkBlitOptions opts;
    EXPECT(bk_ecs_place_sprite(&draws[0], 16, 8, &sheet, cam, &x, &y, &opts) == 1);
    CHECK(bk_surface_blit_ex(by_hand, sheet_img, x, y, &opts));
    EXPECT(memcmp(bk_surface_pixels(screen), bk_surface_pixels(by_hand), 160 * 120 * 4) == 0);

    /* Editor views in a Ui: an inspector of the player and an outliner. */
    BkUi *ui = NULL;
    CHECK(bk_ui_new(320, 240, &ui));
    uint32_t insp_id = 0, tree = 0, widget = 0;
    CHECK(bk_ui_add_inspector(ui, BK_UI_ROOT, &insp_id));
    BkEcsInspector *insp = NULL;
    CHECK(bk_ecs_inspector_new(w, player, &insp));
    BkUiPropertySource props;
    CHECK(bk_ecs_inspector_source(insp, &props));
    CHECK(bk_ui_set_inspector_source(ui, insp_id, &props));
    uint64_t pos_key = ((uint64_t)BK_ECS_C_TRANSFORM2D << 32) | (1u << 8);
    CHECK(bk_ui_inspector_widget(ui, insp_id, pos_key, &widget));
    EXPECT(widget != 0);
    CHECK(bk_ecs_inspector_set_entity(insp, torch));
    CHECK(bk_ui_inspector_refresh(ui, insp_id));
    CHECK(bk_ui_add_tree(ui, BK_UI_ROOT, &tree));
    BkUiRowSource rows;
    CHECK(bk_ecs_outliner_source(w, &rows));
    CHECK(bk_ui_set_view_source(ui, tree, &rows));
    size_t count = 0;
    CHECK(bk_ui_view_row_count(ui, tree, &count));
    EXPECT(count == 2);

    CHECK(bk_ui_free(ui));
    CHECK(bk_ecs_inspector_free(insp));
    bk_surface_free(screen);
    bk_surface_free(by_hand);
    bk_surface_free(sheet_img);
    CHECK(bk_ecs_schedule_free(s));
    CHECK(bk_ecs_physics_sync_free(ps));
    CHECK(bk_ecs_anim_sync_free(as));
    CHECK(bk_ecs_emitter_sync_free(es));
    CHECK(bk_ecs_camera_sync_free(cs));
    CHECK(bk_ecs_world_free(w));
    CHECK(bk_physics_world_free(phys));
    CHECK(bk_particle_set_free(set));
    CHECK(bk_camera_free(cam));
    EXPECT(bk_ecs_world_live_handles() == 0 && bk_ecs_physics_sync_live_handles() == 0);
    EXPECT(bk_ecs_anim_sync_live_handles() == 0 && bk_ecs_emitter_sync_live_handles() == 0);
    EXPECT(bk_ecs_camera_sync_live_handles() == 0 && bk_ecs_inspector_live_handles() == 0);
    printf("ECS sync C ABI ok\n");
    return 0;
}
