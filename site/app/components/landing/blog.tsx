import Image from 'next/image';
import { ArrowRight, ArrowUpRight } from 'lucide-react';
import { posts, type Post } from '@/lib/posts';
import './blog.css';

export function PostCover({ post, eager = false }: { post: Post; eager?: boolean }) {
  return (
    <div className="f-cover">
      <Image
        src={'/blog/' + post.cover + '.webp'}
        alt=""
        width={1280}
        height={720}
        loading={eager ? 'eager' : 'lazy'}
      />
    </div>
  );
}

export function PostCard({ post, featured = false }: { post: Post; featured?: boolean }) {
  const Heading = featured ? 'h2' : 'h3';
  return (
    <a className={featured ? 'f-article-card f-featured' : 'f-article-card'} href={'/blog/' + post.slug}>
      <PostCover post={post} eager={featured} />
      <div className="f-article-intro">
        <span className="f-post-topic">{post.topic}</span>
        <Heading>
          {post.title}
          {!featured && <ArrowUpRight size={20} />}
        </Heading>
        <p>{post.summary}</p>
        {featured && (
          <span className="f-link">
            Read article <ArrowRight size={16} />
          </span>
        )}
      </div>
    </a>
  );
}

export function LatestPosts() {
  return (
    <section className="f-wrap f-section f-news" id="blog">
      <div className="f-news-head">
        <h2 className="f-h2">
          From the <em>Floor blog.</em>
        </h2>
        <a href="/blog" className="f-link">
          View all posts <ArrowRight size={16} />
        </a>
      </div>
      <div className="f-post-grid">
        {posts.slice(0, 3).map((post) => (
          <PostCard key={post.slug} post={post} />
        ))}
      </div>
    </section>
  );
}
