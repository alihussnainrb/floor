import { PostCard } from '@/components/landing/blog';
import { posts } from '@/lib/posts';
import { pageMeta } from '@/lib/seo';

const title = 'Floor Blog';
const description =
  'Engineering notes and practical guides for building, testing and deploying apps with Floor.';
export const metadata = {
  title: { absolute: title },
  description,
  ...pageMeta({ title, description, path: '/blog' }),
};

export default function Blog() {
  return (
    <main id="main" className="f-wrap f-blog">
      <h1 className="f-h2">
        Floor <em>Blog.</em>
      </h1>
      <PostCard featured post={posts[0]} />
      <h2 className="f-post-list-title">More articles</h2>
      <div className="f-post-grid">
        {posts.slice(1).map((post) => (
          <PostCard post={post} key={post.slug} />
        ))}
      </div>
    </main>
  );
}
